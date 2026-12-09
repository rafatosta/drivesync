//! Reconcile durable intents without interpreting a lost response as an absent effect.
//!
//! Initial uploads retain their reserved identity across expired or unrecorded sessions.
//! A provider may authorize conditional metadata resumption only under the original
//! revision, execution identity and journal. The ordinary executor must revalidate
//! source, scope, policy and ancestry; a failed resumption remains uncertain because
//! an earlier request may still apply. Confirmation additionally checks the source
//! after the effect. This relies on the provider atomically enforcing If-Match,
//! rather than on internal locks preventing external changes (RFC 9110, §13.1.1).
//! See <https://www.rfc-editor.org/rfc/rfc9110.html#section-13.1.1>.
//!
//! Transaction recovery concepts (durable identity, logging and restart) are
//! discussed by Gray and Reuter, *Transaction Processing: Concepts and Techniques*,
//! chapters 9–11, <https://www.vldb.org/dblp/db/books/dbtext/Gray93.html>.
//! The Engine adapts these concepts to external effects whose outcome may be
//! unknown: recovery verifies or conditionally resumes the same durable intent,
//! rather than assuming rollback or blindly replaying a mutation. This is not a
//! distributed commit protocol. Harness recovery scenarios and F5 exercise these
//! boundaries with lost responses, interrupted effects and reopen.
use super::*;
use crate::synchronization::SynchronizationItem;

pub(super) fn record(
    config: &OperatorConfig,
    r: &ExecuteOperationRequest,
    fs: &Filesystem,
    reserved_remote_id: Option<RemoteId>,
) -> Result<RecoveryRecord, OperatorError> {
    Ok(RecoveryRecord {
        account_id: config.account_id.clone(),
        provider_id: config.provider_id.clone(),
        sync_root_id: config.sync_root_id.clone(),
        local_root: config.local_root.clone(),
        remote_root_id: config.remote_root_id.clone(),
        root_identity: fs.root_identity()?,
        parent_identity: fs.operation_parent_identity(&r.operation)?,
        destination_parent_identity: if matches!(
            r.operation.action,
            OperationAction::RenameLocal | OperationAction::MoveLocal
        ) {
            Some(fs.parent_identity(&Filesystem::movement_target(&r.operation)?)?)
        } else {
            None
        },
        command: r.operation.clone(),
        execution_id: r.execution_id.clone(),
        identity: r.identity.clone(),
        expected_revision: r.expected_revision,
        local: r.local.clone(),
        remote: r.remote.clone(),
        completed_steps: r.completed_steps.clone(),
        reserved_remote_id,
        stage_path: if matches!(
            r.operation.action,
            OperationAction::CreateLocalDirectory
                | OperationAction::Download
                | OperationAction::UpdateLocalContent
                | OperationAction::CreateLocalShortcut
                | OperationAction::MigrateNativeReference
                | OperationAction::CreatePlaceholder
                | OperationAction::Materialize
        ) {
            Some(Filesystem::stage_path(r)?)
        } else {
            None
        },
        stage_identity: None,
        transfer: None,
        remote_ancestry: None,
        conflict_archive: None,
        local_trash: None,
    })
}
impl PersistingOperator {
    #[cfg(test)]
    pub(super) async fn prepare(
        &self,
        r: &ExecuteOperationRequest,
    ) -> Result<RecoveryRecord, OperatorError> {
        self.prepare_with_context(r, None).await
    }

    pub(super) async fn prepare_with_context(
        &self,
        r: &ExecuteOperationRequest,
        context: Option<&crate::activity::ActivityContext>,
    ) -> Result<RecoveryRecord, OperatorError> {
        if matches!(
            r.operation.action,
            OperationAction::CreateLocalDirectory
                | OperationAction::Download
                | OperationAction::CreateRemoteDirectory
                | OperationAction::CreateLocalShortcut
                | OperationAction::MigrateNativeReference
                | OperationAction::CreatePlaceholder
                | OperationAction::Materialize
                | OperationAction::Upload
        ) {
            let remote_parents = if matches!(
                r.operation.action,
                OperationAction::Upload | OperationAction::CreateRemoteDirectory
            ) {
                r.operation.parent_id.iter().cloned().collect::<Vec<_>>()
            } else {
                match &r.remote.parents {
                    Evidence::Known(parents) => parents.clone(),
                    _ => return Err(filesystem::stale()),
                }
            };
            let Evidence::Known(local_parent) = &r.local.parent else {
                return Err(filesystem::stale());
            };
            self.confirmed_parent_with_context(local_parent, &remote_parents, context)
                .ok_or_else(filesystem::stale)?;
        }
        if matches!(
            r.operation.action,
            OperationAction::MoveLocal | OperationAction::MoveRemote
        ) {
            let (local, remote) = if r.operation.action == OperationAction::MoveLocal {
                (
                    r.operation.parent.clone().ok_or_else(filesystem::stale)?,
                    match &r.remote.parents {
                        Evidence::Known(ids) => ids.clone(),
                        _ => return Err(filesystem::stale()),
                    },
                )
            } else {
                (
                    match &r.local.parent {
                        Evidence::Known(p) => p.clone(),
                        _ => return Err(filesystem::stale()),
                    },
                    r.operation.parent_id.iter().cloned().collect(),
                )
            };
            self.confirmed_parent_with_context(&local, &remote, context)
                .ok_or_else(filesystem::stale)?;
        }
        let reserved = self.remote.reserve(&self.config, r).await?;
        record(&self.config, r, &self.filesystem, reserved)
    }
    pub(super) fn validate_recovery(&self, record: &RecoveryRecord) -> Result<(), RecoveryIssue> {
        if record.account_id != self.config.account_id
            || record.provider_id != self.config.provider_id
            || record.sync_root_id != self.config.sync_root_id
            || record.local_root != self.config.local_root
            || record.remote_root_id != self.config.remote_root_id
            || record.identity.account_id != record.account_id
            || record.identity.sync_root_id != record.sync_root_id
            || record.identity.item_id.as_ref() != Some(&record.command.item_ref)
            || record.command.remote_id != record.identity.remote_id
        {
            return Err(RecoveryIssue::ScopeMismatch);
        }
        if self.filesystem.validate_root().is_err()
            || self.filesystem.root_identity().ok().as_ref() != Some(&record.root_identity)
        {
            return Err(RecoveryIssue::RootChanged);
        }
        if self
            .filesystem
            .operation_parent_identity(&record.command)
            .map_err(|_| RecoveryIssue::ParentChanged)?
            != record.parent_identity
        {
            return Err(RecoveryIssue::ParentChanged);
        }
        if matches!(
            record.command.action,
            OperationAction::RenameLocal | OperationAction::MoveLocal
        ) && Filesystem::movement_target(&record.command)
            .ok()
            .and_then(|p| self.filesystem.parent_identity(&p).ok())
            != record.destination_parent_identity
        {
            return Err(RecoveryIssue::ParentChanged);
        }
        if !matches!(
            record.command.action,
            OperationAction::RestoreRemote
                | OperationAction::TrashRemote
                | OperationAction::RemoveLocal
                | OperationAction::CreateLocalDirectory
                | OperationAction::Download
                | OperationAction::CreateLocalShortcut
                | OperationAction::MigrateNativeReference
                | OperationAction::CreatePlaceholder
                | OperationAction::Materialize
                | OperationAction::CreateRemoteDirectory
                | OperationAction::Upload
                | OperationAction::UpdateRemoteContent
                | OperationAction::UpdateLocalContent
                | OperationAction::RenameLocal
                | OperationAction::MoveLocal
                | OperationAction::RenameRemote
                | OperationAction::MoveRemote
        ) {
            return Err(RecoveryIssue::UnsupportedAction);
        }
        Ok(())
    }
    async fn recover_all(
        &self,
        checking: interfaces::RecoveryObserver<'_>,
        span: &Span,
    ) -> Result<Vec<RecoveryResult>, OperatorError> {
        use activity::{Progress, Unit};
        span.phase(Phase::Acquire, State::Waiting(Wait::OperatorGate));
        let _guard = self.gate.write().await;
        span.phase(Phase::Acquire, State::Waiting(Wait::Inventory));
        let inventory_context = span.activity_context();
        let _lease = self
            .inventory
            .execution_lease_with_context(inventory_context.as_ref())
            .map_err(|_| OperatorError::new(OperatorErrorKind::Unavailable))?;
        span.phase(Phase::ReadRecovery, State::Waiting(Wait::Inventory));
        let snapshots = self
            .inventory
            .enumerate_with_context(
                InventoryScopeQuery {
                    account_id: self.config.account_id.clone(),
                    sync_root_id: self.config.sync_root_id.clone(),
                },
                inventory_context.as_ref(),
            )
            .map_err(|_| OperatorError::new(OperatorErrorKind::Unavailable))?;
        span.progress(
            Progress::Count {
                unit: Unit::Items,
                completed: snapshots.len() as u64,
                total: Some(snapshots.len() as u64),
            },
            true,
        );
        span.phase(Phase::Reconcile, State::Running);
        let total = span.enabled().then(|| {
            snapshots
                .iter()
                .flat_map(|snapshot| &snapshot.pending_operations)
                .filter(|entry| recoverable(entry.state))
                .count() as u64
        });
        let mut inspected = 0;
        let mut results = Vec::new();
        for mut snapshot in snapshots {
            for pending in snapshot
                .pending_operations
                .clone()
                .into_iter()
                .filter(|p| recoverable(p.state))
            {
                inspected += 1;
                span.progress(
                    Progress::Count {
                        unit: Unit::RecoveryRecords,
                        completed: inspected,
                        total,
                    },
                    false,
                );
                let item = SynchronizationItem {
                    item_id: snapshot.identity.item_id.clone(),
                    local_path: snapshot.local_path.clone().or_else(|| {
                        pending
                            .recovery
                            .as_ref()
                            .and_then(|r| r.command.local_path.clone())
                    }),
                    display_name: pending
                        .recovery
                        .as_ref()
                        .and_then(|r| r.command.name.clone()),
                    remote_id: snapshot
                        .identity
                        .remote_id
                        .clone()
                        .or(pending.remote_id.clone()),
                };
                // Excluded editor artifacts retain their journal without replaying mutations.
                if item
                    .local_path
                    .as_deref()
                    .is_some_and(crate::projections::libreoffice_lock_path)
                {
                    continue;
                }
                let mut attempt = Span::execution(
                    &self.config,
                    Kind::RecoverItem(pending.action),
                    Some(&pending.id),
                    Some(&pending.item_id),
                    Phase::Validate,
                );
                // The observer carries the existing public item projection only.
                checking(item.clone());
                let outcome = attempt
                    .within(Box::pin(self.recover_item(&snapshot, &pending, &attempt)))
                    .await;
                let (assessment, receipt) = match outcome {
                    Ok(outcome) => outcome,
                    Err(error) => {
                        attempt.finish(Outcome::Failed);
                        return Err(error);
                    }
                };
                attempt.finish(if receipt.status != WriteStatus::Written {
                    Outcome::Inconclusive(RecoveryIssue::InventoryConflict)
                } else if assessment.outcome == ExecutionEffect::Unknown {
                    Outcome::Inconclusive(
                        assessment
                            .issue
                            .unwrap_or(RecoveryIssue::RemoteInconclusive),
                    )
                } else {
                    Outcome::Complete
                });
                let changed = receipt.status == WriteStatus::Written;
                if let Some(revision) = receipt.revision {
                    snapshot.revision = revision;
                }
                results.push(RecoveryResult {
                    action: pending.action,
                    operation_id: pending.id,
                    item,
                    assessment: if changed {
                        assessment
                    } else {
                        RecoveryAssessment::unknown(RecoveryIssue::InventoryConflict)
                    },
                    inventory_write: Some(receipt),
                });
                // A concurrent writer invalidates this captured revision for any remaining records.
                if !changed {
                    break;
                }
            }
        }
        span.progress(
            Progress::Count {
                unit: Unit::RecoveryRecords,
                completed: inspected,
                total,
            },
            true,
        );
        Ok(results)
    }

    async fn recover_item(
        &self,
        snapshot: &InventorySnapshot,
        pending: &PendingOperation,
        attempt: &Span,
    ) -> Result<(RecoveryAssessment, InventoryWriteResult), OperatorError> {
        let mut revision = Some(snapshot.revision);
        let mut assessment = match pending.recovery.as_ref() {
            None => RecoveryAssessment::unknown(RecoveryIssue::MissingCommand),
            Some(record)
                if record.execution_id != pending.id
                    || record.command.action != pending.action
                    || record.command.item_ref != pending.item_id
                    || snapshot.identity.item_id.as_ref() != Some(&pending.item_id) =>
            {
                RecoveryAssessment::unknown(RecoveryIssue::ScopeMismatch)
            }
            Some(record)
                if !super::super::preferences::allowed_operation(
                    self.config.preferences,
                    &record.command,
                ) =>
            {
                RecoveryAssessment::unknown(RecoveryIssue::ScopeMismatch)
            }
            Some(record) => match self.validate_recovery(record) {
                Err(issue) => RecoveryAssessment::unknown(issue),
                Ok(()) if pending.state == OperationState::Pending => RecoveryAssessment {
                    outcome: ExecutionEffect::NotApplied,
                    issue: Some(RecoveryIssue::NotDispatched),
                    effect: None,
                },
                Ok(()) => {
                    attempt.phase(Phase::Reconcile, State::Running);
                    self.remote
                        .reconcile(&self.config, record, &self.filesystem)
                        .await
                }
            },
        };
        if super::super::preferences::allowed(self.config.preferences, pending.action)
            && pending.action == OperationAction::MigrateNativeReference
            && (assessment.outcome == ExecutionEffect::Applied
                || assessment.issue == Some(RecoveryIssue::MigrationIncomplete))
        {
            if let Some(record) = &pending.recovery {
                let request = ExecuteOperationRequest {
                    operation: record.command.clone(),
                    execution_id: record.execution_id.clone(),
                    expected_revision: revision,
                    identity: record.identity.clone(),
                    local: record.local.clone(),
                    remote: record.remote.clone(),
                    completed_steps: record.completed_steps.clone(),
                };
                let journal = Journal::new(
                    self.inventory.clone(),
                    request,
                    snapshot.revision,
                    (**record).clone(),
                );
                match self.filesystem.migrated(record, Some(&journal)) {
                    Ok(Some(local)) => {
                        if let Some(effect) = &mut assessment.effect {
                            effect.local = Some(local);
                            effect.verified = true;
                        }
                        assessment.outcome = ExecutionEffect::Applied;
                        assessment.issue = None;
                    }
                    _ => {
                        assessment = RecoveryAssessment::unknown(RecoveryIssue::DestinationChanged)
                    }
                }
                revision = journal.revision();
            }
        }
        let upload_resume = matches!(
            assessment.issue,
            Some(RecoveryIssue::TransferIncomplete | RecoveryIssue::TransferExpired)
        );
        let metadata_resume = assessment.issue == Some(RecoveryIssue::ConditionalWritePending);
        if (upload_resume || metadata_resume)
            && pending.recovery.as_ref().is_some_and(|r| {
                super::super::preferences::allowed_operation(self.config.preferences, &r.command)
            })
            && (pending.state == OperationState::Running
                || (pending.state == OperationState::AppliedUnconfirmed
                    && !pending
                        .applied_effect
                        .as_ref()
                        .is_some_and(|effect| effect.verified)))
        {
            if let Some(record) = pending.recovery.as_ref().filter(|r| {
                (upload_resume && r.command.action == OperationAction::Upload)
                    || (metadata_resume
                        && matches!(
                            r.command.action,
                            OperationAction::RenameRemote
                                | OperationAction::MoveRemote
                                | OperationAction::TrashRemote
                                | OperationAction::RestoreRemote
                        ))
            }) {
                let parent_valid = if upload_resume {
                    match &record.local.parent {
                        Evidence::Known(parent) => self
                            .confirmed_parent_with_context(
                                parent,
                                &record.command.parent_id.iter().cloned().collect::<Vec<_>>(),
                                attempt.activity_context().as_ref(),
                            )
                            .is_some(),
                        _ => false,
                    }
                } else {
                    true
                };
                if parent_valid {
                    let request = ExecuteOperationRequest {
                        operation: record.command.clone(),
                        execution_id: record.execution_id.clone(),
                        expected_revision: Some(snapshot.revision),
                        identity: record.identity.clone(),
                        local: record.local.clone(),
                        remote: record.remote.clone(),
                        completed_steps: record.completed_steps.clone(),
                    };
                    if self.validate_consent(&request, snapshot).is_err() {
                        assessment = RecoveryAssessment::unknown(RecoveryIssue::SourceChanged);
                    } else {
                        let journal = Journal::new(
                            self.inventory.clone(),
                            request.clone(),
                            snapshot.revision,
                            (**record).clone(),
                        );
                        attempt.phase(Phase::Resume, State::Running);
                        assessment = if upload_resume {
                            self.remote
                                .resume_upload(&self.config, record, &self.filesystem, &journal)
                                .await
                        } else {
                            // This provider explicitly supplied ConditionalWritePending.
                            // Reuse the durable execution identity and original revision,
                            // with ordinary executor preconditions and journal checkpoints.
                            // A failed attempt says nothing about the older request's effect.
                            match self
                                .remote
                                .execute(&self.config, &request, &self.filesystem, Some(&journal))
                                .await
                            {
                                Ok(mut effect) if effect.verified => {
                                    let source =
                                        if record.command.action == OperationAction::TrashRemote {
                                            self.filesystem
                                                .confirm_scope_absence(
                                                    &record.local,
                                                    &self.config.sync_root_id,
                                                    &self.config.provider_id,
                                                )
                                                .map(|()| record.local.clone())
                                        } else {
                                            self.filesystem.check(&record.local)
                                        };
                                    match source {
                                        Ok(local) => {
                                            effect.local = Some(local);
                                            RecoveryAssessment {
                                                outcome: ExecutionEffect::Applied,
                                                issue: None,
                                                effect: Some(effect),
                                            }
                                        }
                                        Err(_) => RecoveryAssessment::unknown(
                                            RecoveryIssue::SourceChanged,
                                        ),
                                    }
                                }
                                _ => RecoveryAssessment::unknown(RecoveryIssue::RemoteInconclusive),
                            }
                        };
                        revision = journal.revision();
                    }
                } else {
                    assessment = RecoveryAssessment::unknown(RecoveryIssue::ParentChanged);
                }
            }
        }
        if assessment.outcome != ExecutionEffect::Unknown {
            if let Some(record) = &pending.recovery {
                if let Err(issue) = self.validate_recovery(record) {
                    assessment = RecoveryAssessment::unknown(issue);
                }
            }
        }
        let mut identity = snapshot.identity.clone();
        if let Some(effect) = &assessment.effect {
            if let Some(local) = &effect.local {
                identity.local_identity = local.identity.clone();
            }
            if effect.remote_id.is_some() {
                identity.remote_id = effect.remote_id.clone();
            }
        }
        let observed = match assessment.outcome {
            ExecutionEffect::NotApplied => Effect::NotApplied,
            ExecutionEffect::Applied
                if assessment
                    .effect
                    .as_ref()
                    .is_some_and(|effect| effect.verified) =>
            {
                Effect::Verified
            }
            ExecutionEffect::Applied => Effect::Applied,
            ExecutionEffect::Unknown => Effect::Uncertain,
        };
        attempt.effect(observed, false);
        attempt.phase(Phase::PersistEffect, State::Running);
        let mut receipt = activity::persist(Phase::PersistEffect, |context| {
            self.inventory.write_with_context(
                InventoryWrite {
                    operation_id: pending.id.clone(),
                    item_id: pending.item_id.clone(),
                    identity: identity.clone(),
                    expected_revision: revision,
                    effect: PersistedEffect::RecoveryObserved {
                        outcome: assessment.outcome,
                        issue: assessment.issue,
                        effect: assessment.effect.clone().map(Box::new),
                    },
                    recorded_at: now(),
                },
                context,
            )
        });
        attempt.effect(
            observed,
            observed != Effect::NotApplied && receipt.status == WriteStatus::Written,
        );
        if receipt.status == WriteStatus::Written && assessment.outcome == ExecutionEffect::Applied
        {
            attempt.phase(Phase::Confirm, State::Running);
            let effect = assessment.effect.as_ref().ok_or_else(filesystem::stale)?;
            let inventory_context = attempt.activity_context();
            let confirmed = match self.convergence_with_context(effect, inventory_context.as_ref())
            {
                Some((baseline, parent)) => PersistedEffect::BaselineConfirmed { baseline, parent },
                None => PersistedEffect::OperationConfirmed,
            };
            receipt = activity::persist(Phase::Confirm, |context| {
                self.inventory.write_with_context(
                    InventoryWrite {
                        operation_id: pending.id.clone(),
                        item_id: pending.item_id.clone(),
                        identity,
                        expected_revision: receipt.revision,
                        effect: confirmed,
                        recorded_at: now(),
                    },
                    context,
                )
            });
        }
        attempt.receipt(receipt.status);
        Ok((assessment, receipt))
    }
}

fn recoverable(state: OperationState) -> bool {
    matches!(
        state,
        OperationState::Pending | OperationState::Running | OperationState::AppliedUnconfirmed
    )
}
impl PersistingOperator {
    pub(super) fn recover_future<'a>(
        &'a self,
        checking: interfaces::RecoveryObserver<'a>,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<Vec<RecoveryResult>, OperatorError>>
                + Send
                + 'a,
        >,
    > {
        Box::pin(async move {
            let mut span = Span::execution(&self.config, Kind::Recover, None, None, Phase::Receive);
            let result = span.within(self.recover_all(checking, &span)).await;
            span.result(&result);
            result
        })
    }
}
