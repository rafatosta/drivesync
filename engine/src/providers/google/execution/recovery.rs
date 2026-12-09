//! Read-only provider reconciliation by reserved ID, execution marker and current content evidence.
use super::*;
use crate::inventory::models::RecoveryIssue;
impl GoogleOperator {
    /// An unchanged snapshot is not proof that a timed-out conditional write cannot
    /// still apply. Only this provider's original, known revision authorizes retry;
    /// the caller must retain the prepared execution identity and checkpoints.
    pub(super) fn pending_conditional_write(record: &RecoveryRecord) -> RecoveryAssessment {
        let conditional = matches!(&record.remote.version, Evidence::Known(version)
            if crate::providers::valid_revision(*version)
                && record.command.preconditions.as_ref().is_some_and(|p| p.observed_remote_version == Some(*version)));
        RecoveryAssessment::unknown(if conditional {
            RecoveryIssue::ConditionalWritePending
        } else {
            RecoveryIssue::RemoteInconclusive
        })
    }
    pub(super) async fn probe_recovery(
        &self,
        config: &OperatorConfig,
        record: &RecoveryRecord,
        fs: &Filesystem,
        session: &GoogleSession,
    ) -> RecoveryAssessment {
        if let Some(id) = &record.command.conflict_id {
            if record.conflict_archive.as_ref() != Some(id) {
                return RecoveryAssessment {
                    outcome: ExecutionEffect::NotApplied,
                    issue: Some(RecoveryIssue::NotDispatched),
                    effect: None,
                };
            }
            if !fs.conflict_archived(id).unwrap_or(false) {
                return RecoveryAssessment::unknown(RecoveryIssue::DestinationChanged);
            }
        }
        if matches!(
            record.command.action,
            OperationAction::TrashRemote | OperationAction::RemoveLocal
        ) {
            return self.recover_trash(config, record, fs, session).await;
        }
        if record.command.action == OperationAction::Materialize
            && fs.check(&record.local).is_ok()
            && Filesystem::materialization_target(&record.command)
                .is_ok_and(|path| fs.check_absent(&path).is_ok())
        {
            return RecoveryAssessment {
                outcome: ExecutionEffect::NotApplied,
                issue: Some(RecoveryIssue::NotDispatched),
                effect: None,
            };
        }
        if record.command.action == OperationAction::MigrateNativeReference
            && record.stage_identity.is_none()
            && record
                .stage_path
                .as_ref()
                .is_some_and(|p| fs.check_absent(p).is_ok())
            && fs.check(&record.local).is_ok()
            && Filesystem::migration_target(&record.command)
                .is_ok_and(|p| fs.check_absent(&p).is_ok())
        {
            return RecoveryAssessment {
                outcome: ExecutionEffect::NotApplied,
                issue: Some(RecoveryIssue::NotDispatched),
                effect: None,
            };
        }
        match record.command.action {
            OperationAction::RestoreRemote => {
                return Box::pin(self.recover_restoration(config, record, fs, session)).await;
            }
            OperationAction::RenameLocal
            | OperationAction::MoveLocal
            | OperationAction::RenameRemote
            | OperationAction::MoveRemote => {
                let Some(ancestors) = &record.remote_ancestry else {
                    return RecoveryAssessment {
                        outcome: ExecutionEffect::NotApplied,
                        issue: Some(RecoveryIssue::NotDispatched),
                        effect: None,
                    };
                };
                if self.check_ancestry(session, ancestors).await.is_err() {
                    return RecoveryAssessment::unknown(RecoveryIssue::ParentChanged);
                }
                let Some(id) = record.command.remote_id.as_ref() else {
                    return RecoveryAssessment::unknown(RecoveryIssue::MissingCommand);
                };
                if self
                    .within(session, id, &config.remote_root_id)
                    .await
                    .is_err()
                {
                    return RecoveryAssessment::unknown(RecoveryIssue::RemoteInconclusive);
                }
                let snapshot = match self.snapshot(session, id).await {
                    Ok(v) => v,
                    Err(_) => {
                        return RecoveryAssessment::unknown(RecoveryIssue::RemoteInconclusive)
                    }
                };
                let remote = normalize(&snapshot.file);
                let local_action = matches!(
                    record.command.action,
                    OperationAction::RenameLocal | OperationAction::MoveLocal
                );
                let remote_only = record.command.action == OperationAction::RenameRemote
                    && record.command.local_path.is_none()
                    && record.local.path.is_none()
                    && record.local.state != FileState::Present
                    && record
                        .command
                        .preconditions
                        .as_ref()
                        .is_some_and(|pre| pre.local_unchanged == Evidence::NotApplicable);
                let local = if local_action {
                    if !(crate::projections::same_representation(&remote, &record.remote)
                        || remote == record.remote)
                    {
                        return RecoveryAssessment::unknown(RecoveryIssue::SourceChanged);
                    }
                    match fs.moved(record) {
                        Ok(Some(local)) => local,
                        Ok(None) => {
                            return RecoveryAssessment {
                                outcome: ExecutionEffect::NotApplied,
                                issue: Some(RecoveryIssue::NotDispatched),
                                effect: None,
                            }
                        }
                        Err(_) => {
                            return RecoveryAssessment::unknown(RecoveryIssue::DestinationChanged)
                        }
                    }
                } else {
                    let local = match if remote_only {
                        Ok(record.local.clone())
                    } else {
                        fs.check(&record.local)
                    } {
                        Ok(v) => v,
                        Err(_) => return RecoveryAssessment::unknown(RecoveryIssue::SourceChanged),
                    };
                    let mut expected = record.remote.clone();
                    if record.command.action == OperationAction::RenameRemote {
                        expected.name =
                            Evidence::Known(record.command.name.clone().unwrap_or_default());
                    } else {
                        expected.parents =
                            Evidence::Known(record.command.parent_id.iter().cloned().collect());
                    }
                    if remote.version == record.remote.version
                        && remote.name == record.remote.name
                        && remote.parents == record.remote.parents
                        && remote.checksum == record.remote.checksum
                    {
                        // The old HTTP request may still be running. Google can
                        // fence it by executing this same intent under its original
                        // If-Match revision: at most one such mutation can succeed.
                        return Self::pending_conditional_write(record);
                    }
                    if snapshot
                        .file
                        .app_properties
                        .as_ref()
                        .and_then(|p| p.get("drivesyncExecution"))
                        != Some(&record.execution_id.0)
                        || !matches!((&remote.version, &record.remote.version), (Evidence::Known(a), Evidence::Known(b)) if a > b)
                        || remote.name != expected.name
                        || remote.parents != expected.parents
                        || remote.checksum != expected.checksum
                        || remote.size != expected.size
                        || remote.mime_type != expected.mime_type
                        || remote.trashed != expected.trashed
                    {
                        return RecoveryAssessment::unknown(RecoveryIssue::DestinationChanged);
                    }
                    local
                };
                if self
                    .snapshot(session, id)
                    .await
                    .map(|v| normalize(&v.file).version)
                    .ok()
                    != Some(remote.version.clone())
                {
                    return RecoveryAssessment::unknown(RecoveryIssue::SourceChanged);
                }
                if self.check_ancestry(session, ancestors).await.is_err() {
                    return RecoveryAssessment::unknown(RecoveryIssue::ParentChanged);
                }
                let checked = if local_action {
                    fs.moved(record)
                        .and_then(|v| v.ok_or_else(filesystem::stale))
                } else if remote_only {
                    Ok(record.local.clone())
                } else {
                    fs.check(&record.local)
                };
                if !checked.is_ok_and(|current| current == local) {
                    return RecoveryAssessment::unknown(RecoveryIssue::SourceChanged);
                }
                RecoveryAssessment {
                    outcome: ExecutionEffect::Applied,
                    issue: None,
                    effect: Some(AppliedEffect {
                        local: (!remote_only).then_some(local),
                        remote: Some(remote),
                        remote_id: Some(id.clone()),
                        verified: true,
                    }),
                }
            }
            OperationAction::CreateLocalDirectory
            | OperationAction::CreateLocalShortcut
            | OperationAction::MigrateNativeReference
            | OperationAction::CreatePlaceholder
            | OperationAction::Materialize
            | OperationAction::Download
            | OperationAction::UpdateLocalContent => {
                let Some(id) = record.command.remote_id.as_ref() else {
                    return RecoveryAssessment::unknown(RecoveryIssue::MissingCommand);
                };
                if self
                    .within(session, id, &config.remote_root_id)
                    .await
                    .is_err()
                {
                    return RecoveryAssessment::unknown(RecoveryIssue::RemoteInconclusive);
                }
                let remote = match if record.command.action == OperationAction::CreatePlaceholder {
                    self.snapshot_metadata(session, id).await
                } else {
                    self.snapshot(session, id).await
                } {
                    Ok(snapshot) => normalize(&snapshot.file),
                    Err(_) => {
                        return RecoveryAssessment::unknown(RecoveryIssue::RemoteInconclusive)
                    }
                };
                if (matches!(
                    record.command.action,
                    OperationAction::CreateLocalShortcut | OperationAction::MigrateNativeReference
                ) && !crate::projections::same_representation(&remote, &record.remote))
                    || !matches!(remote.version, Evidence::Known(_))
                    || (!matches!(
                        record.command.action,
                        OperationAction::CreateLocalShortcut
                            | OperationAction::MigrateNativeReference
                    ) && record.command.action != OperationAction::UpdateLocalContent
                        && remote.version != record.remote.version)
                    || (record.command.action == OperationAction::UpdateLocalContent
                        && !crate::evidence::unchanged_binary(&remote, &record.remote))
                    || remote.name != record.remote.name
                    || remote.parents != record.remote.parents
                    || remote.trashed != Evidence::Known(false)
                    || (matches!(
                        record.command.action,
                        OperationAction::Download | OperationAction::UpdateLocalContent
                    ) && (remote.checksum != record.remote.checksum
                        || remote.size != record.remote.size))
                    || (!matches!(
                        record.command.action,
                        OperationAction::CreateLocalShortcut
                            | OperationAction::MigrateNativeReference
                    ) && remote.mime_type != record.remote.mime_type)
                {
                    return RecoveryAssessment::unknown(RecoveryIssue::SourceChanged);
                }
                if record.command.action == OperationAction::UpdateLocalContent
                    && record.stage_identity.is_none()
                    && fs.check(&record.local).is_ok()
                {
                    return RecoveryAssessment {
                        outcome: ExecutionEffect::NotApplied,
                        issue: Some(RecoveryIssue::NotDispatched),
                        effect: None,
                    };
                }
                if crate::projections::workspace(&remote)
                    && self
                        .projection_destination(config, session, &remote, false)
                        .await
                        .is_err()
                {
                    return RecoveryAssessment::unknown(RecoveryIssue::DestinationChanged);
                }
                if record.command.action == OperationAction::MigrateNativeReference
                    && Filesystem::migration_target(&record.command)
                        .is_ok_and(|p| fs.check_absent(&p).is_ok())
                    && fs
                        .migration_stage(record)
                        .is_ok_and(|stage| stage.is_some())
                {
                    return RecoveryAssessment {
                        outcome: ExecutionEffect::Unknown,
                        issue: Some(RecoveryIssue::MigrationIncomplete),
                        effect: Some(AppliedEffect {
                            local: None,
                            remote: Some(remote),
                            remote_id: Some(id.clone()),
                            verified: false,
                        }),
                    };
                }
                match if record.command.action == OperationAction::Materialize {
                    fs.materialized(record)
                } else if record.command.action == OperationAction::MigrateNativeReference {
                    fs.migration_publication(record)
                } else {
                    fs.published(record)
                } {
                    Ok(None) => RecoveryAssessment {
                        outcome: ExecutionEffect::NotApplied,
                        issue: Some(RecoveryIssue::NotDispatched),
                        effect: None,
                    },
                    Ok(Some(local)) if crate::evidence::equivalent(&local, &remote) => {
                        let after =
                            match if record.command.action == OperationAction::CreatePlaceholder {
                                self.snapshot_metadata(session, id).await
                            } else {
                                self.snapshot(session, id).await
                            } {
                                Ok(after) => after,
                                Err(_) => {
                                    return RecoveryAssessment::unknown(
                                        RecoveryIssue::RemoteInconclusive,
                                    )
                                }
                            };
                        if normalize(&after.file).version != remote.version {
                            return RecoveryAssessment::unknown(RecoveryIssue::SourceChanged);
                        }
                        let local = match if record.command.action == OperationAction::Materialize {
                            fs.materialized(record)
                        } else if record.command.action == OperationAction::MigrateNativeReference {
                            fs.migration_publication(record)
                        } else {
                            fs.published(record)
                        } {
                            Ok(Some(local)) if crate::evidence::equivalent(&local, &remote) => {
                                local
                            }
                            _ => {
                                return RecoveryAssessment::unknown(
                                    RecoveryIssue::DestinationChanged,
                                )
                            }
                        };
                        RecoveryAssessment {
                            outcome: ExecutionEffect::Applied,
                            issue: None,
                            effect: Some(AppliedEffect {
                                local: Some(local),
                                remote: Some(remote),
                                remote_id: Some(id.clone()),
                                verified: true,
                            }),
                        }
                    }
                    _ => RecoveryAssessment::unknown(RecoveryIssue::DestinationChanged),
                }
            }
            OperationAction::CreateRemoteDirectory
            | OperationAction::Upload
            | OperationAction::UpdateRemoteContent => {
                let Some(id) = record
                    .reserved_remote_id
                    .as_ref()
                    .or(record.command.remote_id.as_ref())
                else {
                    return RecoveryAssessment::unknown(RecoveryIssue::MissingCommand);
                };
                let source = || {
                    if record.command.action == OperationAction::UpdateRemoteContent {
                        fs.reconcile_source(&record.local)
                    } else {
                        fs.check_remote_source(record.command.action, &record.local)
                    }
                };
                let local = match source() {
                    Ok(local) => local,
                    Err(_) => return RecoveryAssessment::unknown(RecoveryIssue::SourceChanged),
                };
                if let Ok(snapshot) = self.snapshot(session, id).await {
                    let file = &snapshot.file;
                    let remote = normalize(file);
                    let marker = file
                        .app_properties
                        .as_ref()
                        .and_then(|values| values.get("drivesyncExecution"));
                    if marker == Some(&record.execution_id.0)
                        && file.name == record.command.name
                        && remote.parents
                            == if record.command.action == OperationAction::UpdateRemoteContent {
                                record.remote.parents.clone()
                            } else {
                                Evidence::Known(record.command.parent_id.iter().cloned().collect())
                            }
                        && (record.command.action != OperationAction::UpdateRemoteContent
                            || matches!((&remote.version,&record.remote.version),(Evidence::Known(after),Evidence::Known(before)) if after > before))
                        && matches!(remote.version,Evidence::Known(version) if version > 0)
                        && crate::evidence::equivalent(&local, &remote)
                        && self
                            .within(session, id, &config.remote_root_id)
                            .await
                            .is_ok()
                    {
                        if let Ok(after) = self.snapshot(session, id).await {
                            if normalize(&after.file).version == remote.version {
                                let local = match source() {
                                    Ok(local) => local,
                                    Err(_) => {
                                        return RecoveryAssessment::unknown(
                                            RecoveryIssue::SourceChanged,
                                        )
                                    }
                                };
                                return RecoveryAssessment {
                                    outcome: ExecutionEffect::Applied,
                                    issue: None,
                                    effect: Some(AppliedEffect {
                                        local: Some(local),
                                        remote: Some(remote),
                                        remote_id: Some(id.clone()),
                                        verified: true,
                                    }),
                                };
                            }
                        }
                    }
                }
                if record.command.action == OperationAction::UpdateRemoteContent
                    && record.transfer.is_some()
                {
                    // Keep the conditional replacement session private; uncertain updates never resume without a fresh write policy.
                    return RecoveryAssessment::unknown(RecoveryIssue::TransferIncomplete);
                }
                if let Some(transfer) = &record.transfer {
                    if transfer.total_bytes
                        != match record.local.size {
                            Evidence::Known(size) => size,
                            _ => return RecoveryAssessment::unknown(RecoveryIssue::SourceChanged),
                        }
                    {
                        return RecoveryAssessment::unknown(RecoveryIssue::SourceChanged);
                    }
                    let upload = GoogleUploadSession {
                        session_uri: transfer.session_uri.clone(),
                        total_bytes: Some(transfer.total_bytes),
                    };
                    match activity::request(
                        Phase::Resume,
                        self.client.query_upload_progress(session, &upload),
                    )
                    .await
                    {
                        Ok(GoogleUploadProgress::Incomplete { .. }) => {
                            return RecoveryAssessment::unknown(RecoveryIssue::TransferIncomplete)
                        }
                        Err(error) if error.kind == GoogleApiError::ExpiredUploadSession => {
                            return RecoveryAssessment::unknown(RecoveryIssue::TransferExpired)
                        }
                        _ => {}
                    }
                }
                if record.command.action == OperationAction::Upload
                    && record.transfer.is_none()
                    && record.reserved_remote_id.is_some()
                {
                    // A 404 is absence OR lost access, never proof of NotApplied. It only
                    // admits an initial-create continuation under the same reserved ID;
                    // that identity, source checks and destination checks prevent duplicates
                    // and overwrites even if an older unrecorded session still exists.
                    let probe = activity::request(
                        Phase::ReadMetadata,
                        self.client.files_get_snapshot(
                            session,
                            &FileId(id.0.clone()),
                            FileGetOptions {
                                fields: Some(FieldMask("id".into())),
                                supports_all_drives: Some(true),
                                ..Default::default()
                            },
                        ),
                    )
                    .await;
                    if matches!(probe, Err(error) if error.kind == GoogleApiError::NotFoundOrInaccessible)
                    {
                        return RecoveryAssessment::unknown(RecoveryIssue::TransferIncomplete);
                    }
                }
                RecoveryAssessment::unknown(RecoveryIssue::RemoteInconclusive)
            }
            _ => RecoveryAssessment::unknown(RecoveryIssue::UnsupportedAction),
        }
    }
}
