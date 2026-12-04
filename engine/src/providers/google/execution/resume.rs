//! Recover initial uploads through fresh progress, or replace expired/unrecorded sessions under the same reserved identity.
use super::*;
use crate::inventory::models::RecoveryIssue;
impl GoogleOperator {
    pub(super) async fn continue_upload(
        &self,
        config: &OperatorConfig,
        record: &RecoveryRecord,
        fs: &Filesystem,
        journal: &dyn ExecutionJournal,
        session: &GoogleSession,
    ) -> RecoveryAssessment {
        let unknown = RecoveryAssessment::unknown;
        if record.command.action != OperationAction::Upload || record.reserved_remote_id.is_none() {
            return unknown(RecoveryIssue::MissingCommand);
        }
        if fs.check(&record.local).is_err() {
            return unknown(RecoveryIssue::SourceChanged);
        }
        let (Some(parent), Some(name)) = (&record.command.parent_id, &record.command.name) else {
            return unknown(RecoveryIssue::MissingCommand);
        };
        if record
            .transfer
            .as_ref()
            .is_some_and(|t| record.local.size != Evidence::Known(t.total_bytes))
        {
            return unknown(RecoveryIssue::SourceChanged);
        }
        if self
            .destination(session, config, parent, name, None)
            .await
            .is_err()
        {
            return unknown(RecoveryIssue::DestinationChanged);
        }
        if fs.validate_root().is_err()
            || fs.root_identity().ok().as_ref() != Some(&record.root_identity)
            || record
                .command
                .local_path
                .as_ref()
                .is_none_or(|path| fs.parent_identity(path).ok() != record.parent_identity)
        {
            return unknown(RecoveryIssue::ParentChanged);
        }
        let transfer = match &record.transfer {
            Some(transfer) => transfer.clone(),
            None => match self.replace_session(record, fs, journal, session).await {
                Ok(transfer) => transfer,
                Err(issue) => return unknown(issue),
            },
        };
        let mut upload = GoogleUploadSession {
            session_uri: transfer.session_uri.clone(),
            total_bytes: Some(transfer.total_bytes),
        };
        let offset = match activity::request(
            Phase::Resume,
            self.client.query_upload_progress(session, &upload),
        )
        .await
        {
            Ok(GoogleUploadProgress::Complete { .. }) => {
                report_resume(transfer.total_bytes, transfer.total_bytes);
                return self.probe_recovery(config, record, fs, session).await;
            }
            Ok(progress) => {
                let offset = match progress {
                    GoogleUploadProgress::Incomplete {
                        received_range: None,
                    } => 0,
                    GoogleUploadProgress::Incomplete {
                        received_range: Some(range),
                    } if range.start == 0 => {
                        let Some(offset) = range.end_inclusive.and_then(|end| end.checked_add(1))
                        else {
                            return unknown(RecoveryIssue::RemoteInconclusive);
                        };
                        offset
                    }
                    _ => return unknown(RecoveryIssue::RemoteInconclusive),
                };
                if offset < transfer.confirmed_offset
                    || offset > transfer.total_bytes
                    || (offset == transfer.total_bytes && offset != 0)
                    || offset % (256 * 1024) != 0
                {
                    return unknown(RecoveryIssue::TransferIncomplete);
                }
                offset
            }
            Err(error) if error.kind == GoogleApiError::ExpiredUploadSession => {
                let replacement = match self.replace_session(record, fs, journal, session).await {
                    Ok(transfer) => transfer,
                    Err(issue) => return unknown(issue),
                };
                upload.session_uri = replacement.session_uri;
                0
            }
            Err(_) => return unknown(RecoveryIssue::RemoteInconclusive),
        };
        report_resume(offset, transfer.total_bytes);
        if fs.validate_root().is_err()
            || fs.root_identity().ok().as_ref() != Some(&record.root_identity)
            || record
                .command
                .local_path
                .as_ref()
                .is_none_or(|p| fs.parent_identity(p).ok() != record.parent_identity)
        {
            return unknown(RecoveryIssue::ParentChanged);
        }
        // The account OS lease excludes competing execution; this CAS rejects stale Inventory facts.
        if journal
            .checkpoint(RecoveryCheckpoint::Transfer(TransferReference {
                session_uri: upload.session_uri.clone(),
                total_bytes: transfer.total_bytes,
                confirmed_offset: offset,
            }))
            .is_err()
        {
            return unknown(RecoveryIssue::InventoryConflict);
        }
        let request = ExecuteOperationRequest {
            operation: record.command.clone(),
            execution_id: record.execution_id.clone(),
            expected_revision: Some(record.expected_revision.unwrap_or(0)),
            identity: record.identity.clone(),
            local: record.local.clone(),
            remote: record.remote.clone(),
            completed_steps: record.completed_steps.clone(),
        };
        if self
            .transfer(
                session,
                &request,
                fs,
                UploadCursor {
                    session: upload,
                    offset,
                },
                None,
                Some(journal),
            )
            .await
            .is_err()
        {
            if fs.check(&record.local).is_err() {
                return unknown(RecoveryIssue::SourceChanged);
            }
            // A lost final response may hide successful completion of the replacement.
            let current = journal.record();
            return self.probe_recovery(config, &current, fs, session).await;
        }
        // Completion can precede stable readback metadata. Retry observations only, never content.
        for attempt in 0..3 {
            let assessment = self.probe_recovery(config, record, fs, session).await;
            if attempt == 2
                || assessment.outcome == ExecutionEffect::Applied
                || !matches!(
                    assessment.issue,
                    Some(
                        RecoveryIssue::RemoteInconclusive
                            | RecoveryIssue::TransferExpired
                            | RecoveryIssue::TransferIncomplete
                    )
                )
            {
                return assessment;
            }
            let mut retry = Span::start(Phase::VerifyEffect, State::Waiting(Wait::Retry));
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            retry.finish(Outcome::Complete);
        }
        unreachable!()
    }
    async fn replace_session(
        &self,
        record: &RecoveryRecord,
        fs: &Filesystem,
        journal: &dyn ExecutionJournal,
        session: &GoogleSession,
    ) -> Result<TransferReference, RecoveryIssue> {
        fs.check(&record.local)
            .map_err(|_| RecoveryIssue::SourceChanged)?;
        let id = record
            .reserved_remote_id
            .as_ref()
            .ok_or(RecoveryIssue::MissingCommand)?;
        let total = match record.local.size {
            Evidence::Known(total) => total,
            _ => return Err(RecoveryIssue::SourceChanged),
        };
        // The same reserved ID prevents a second file even if a previous completion
        // was not observable. Do not replace sessions for updates to existing files.
        let metadata = GoogleFileWrite {
            id: Some(FileId(id.0.clone())),
            name: GooglePatch::Set(
                record
                    .command
                    .name
                    .clone()
                    .ok_or(RecoveryIssue::MissingCommand)?,
            ),
            parents: GooglePatch::Set(vec![FileId(
                record
                    .command
                    .parent_id
                    .as_ref()
                    .ok_or(RecoveryIssue::MissingCommand)?
                    .0
                    .clone(),
            )]),
            app_properties: GooglePatch::Set(std::collections::BTreeMap::from([(
                "drivesyncExecution".into(),
                record.execution_id.0.clone(),
            )])),
            ..Default::default()
        };
        let upload = activity::request(
            Phase::PrepareUpload,
            self.client.start_resumable_create(
                session,
                metadata,
                FileCreateOptions {
                    fields: Some(FieldMask(FIELDS.into())),
                    supports_all_drives: Some(true),
                    ..Default::default()
                },
                Some(total),
            ),
        )
        .await
        .map_err(|_| RecoveryIssue::RemoteInconclusive)?;
        let transfer = TransferReference {
            session_uri: upload.session_uri,
            total_bytes: total,
            confirmed_offset: 0,
        };
        let checkpoint = if journal.record().transfer.is_some() {
            RecoveryCheckpoint::RestartTransfer(transfer.clone())
        } else {
            RecoveryCheckpoint::Transfer(transfer.clone())
        };
        journal
            .checkpoint(checkpoint)
            .map_err(|_| RecoveryIssue::InventoryConflict)?;
        Ok(transfer)
    }
}

fn report_resume(offset: u64, total: u64) {
    let mut span = Span::start(Phase::Resume, State::Running);
    span.progress(
        Progress::Bytes(Bytes {
            confirmed: Some(offset),
            total: Some(total),
            ..Bytes::default()
        }),
        true,
    );
    span.finish(Outcome::Complete);
}
