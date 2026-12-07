//! Tagged staging makes publication attributable across process loss without trusting a path/hash alone.
use super::*;
use crate::inventory::models::{RecoveryCheckpoint, RecoveryRecord};
use crate::orchestrator::operations::journal::ExecutionJournal;
const MARKER: &std::ffi::CStr = c"user.drivesync.execution";
fn identity(meta: &std::fs::Metadata) -> LocalIdentity {
    LocalIdentity {
        device_id: meta.dev(),
        inode: meta.ino(),
        mount_id: None,
        birth_ns: crate::models::birth_ns(meta),
    }
}
impl Filesystem {
    pub(in crate::orchestrator::operations) fn root_identity(
        &self,
    ) -> Result<LocalIdentity, OperatorError> {
        Ok(identity(&self.root.metadata().map_err(error)?))
    }
    pub(in crate::orchestrator::operations) fn parent_identity(
        &self,
        path: &StdPath,
    ) -> Result<LocalIdentity, OperatorError> {
        Ok(identity(
            &self.entry(path)?.parent.metadata().map_err(error)?,
        ))
    }
    pub(in crate::orchestrator::operations) fn stage_path(
        request: &ExecuteOperationRequest,
    ) -> Result<PathBuf, OperatorError> {
        Ok(request
            .operation
            .local_path
            .as_ref()
            .ok_or_else(invalid)?
            .with_file_name(format!(
                ".drivesync-transfer-{}",
                execution_key(&request.execution_id)
            )))
    }
    pub(super) fn mark_stage(
        &self,
        file: &File,
        request: &ExecuteOperationRequest,
        path: &StdPath,
        journal: &dyn ExecutionJournal,
    ) -> Result<(), OperatorError> {
        let record = journal.record();
        if record.stage_path.as_deref() != Some(path)
            || record.command != request.operation
            || record.execution_id != request.execution_id
        {
            return Err(stale());
        }
        let marker = request.execution_id.0.as_bytes();
        if unsafe {
            libc::fsetxattr(
                file.as_raw_fd(),
                MARKER.as_ptr(),
                marker.as_ptr().cast(),
                marker.len(),
                libc::XATTR_CREATE,
            )
        } != 0
        {
            return Err(io_error(
                "fsetxattr(execution marker)",
                std::io::Error::last_os_error(),
            )
            .uncertain());
        }
        file.sync_all()
            .map_err(|e| io_error("fsync(staged file)", e).uncertain())?;
        self.entry(path)?
            .parent
            .sync_all()
            .map_err(|e| io_error("fsync(stage parent)", e).uncertain())?;
        journal.checkpoint(RecoveryCheckpoint::LocalStage(identity(
            &file.metadata().map_err(error)?,
        )))
    }
    pub(super) fn create_staged_directory(
        &self,
        request: &ExecuteOperationRequest,
        journal: &dyn ExecutionJournal,
    ) -> Result<LocalState, OperatorError> {
        let path = request.operation.local_path.as_ref().ok_or_else(invalid)?;
        self.check_absent(path)?;
        let stage_path = Self::stage_path(request)?;
        let stage = self.entry(&stage_path)?;
        let destination = self.entry(path)?;
        if unsafe { libc::mkdirat(stage.parent.as_raw_fd(), stage.name.as_ptr(), 0o700) } != 0 {
            return Err(error(std::io::Error::last_os_error()));
        }
        let file = directory(&stage.anchored()).map_err(OperatorError::uncertain)?;
        self.mark_stage(&file, request, &stage_path, journal)?;
        rename(&stage, &destination, libc::RENAME_NOREPLACE).map_err(OperatorError::uncertain)?;
        destination
            .parent
            .sync_all()
            .map_err(|e| io_error("fsync(stage parent)", e).uncertain())?;
        self.observe(path).map_err(OperatorError::uncertain)
    }
    /// The marker and persisted staged inode are both necessary; a matching name/hash is insufficient.
    pub(in crate::orchestrator::operations) fn published(
        &self,
        record: &RecoveryRecord,
    ) -> Result<Option<LocalState>, OperatorError> {
        let path = record.command.local_path.as_ref().ok_or_else(invalid)?;
        let Some(expected) = &record.stage_identity else {
            self.check_absent(path)?;
            return Ok(None);
        };
        let local = self.observe(path)?;
        if local.identity != Evidence::Known(expected.clone()) {
            return Err(stale());
        }
        let entry = self.entry(path)?;
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(entry.anchored())
            .map_err(error)?;
        let meta = file.metadata().map_err(error)?;
        if identity(&meta) != *expected
            || (record.command.action == OperationAction::CreateLocalShortcut
                && meta.mode() & 0o777 != 0o444)
        {
            return Err(stale());
        }
        let mut marker = vec![0u8; 256];
        let count = unsafe {
            libc::fgetxattr(
                file.as_raw_fd(),
                MARKER.as_ptr(),
                marker.as_mut_ptr().cast(),
                marker.len(),
            )
        };
        if count < 0 || &marker[..count as usize] != record.execution_id.0.as_bytes() {
            return Err(stale());
        }
        entry.parent.sync_all().map_err(error)?;
        Ok(Some(local))
    }
}

impl Filesystem {
    pub(in crate::orchestrator::operations) fn materialization_target(
        operation: &Operation,
    ) -> Result<PathBuf, OperatorError> {
        let source = operation.local_path.as_ref().ok_or_else(invalid)?;
        let name = operation
            .name
            .as_deref()
            .filter(|name| crate::projections::valid_name(name))
            .ok_or_else(invalid)?;
        if source.file_name().and_then(|s| s.to_str()) != Some(&format!("{name}.dsync")) {
            return Err(stale());
        }
        Ok(source.with_file_name(name))
    }
    pub(super) fn finish_materialization(
        &self,
        operation: &Operation,
        local: &LocalState,
    ) -> Result<LocalState, OperatorError> {
        let source = operation.local_path.as_ref().ok_or_else(invalid)?;
        let target = Self::materialization_target(operation)?;
        let current = self.observe(source)?;
        if current.identity != local.identity
            || current.checksum != local.checksum
            || current.representation
                != Evidence::Known(crate::placeholder::LocalRepresentation::Content)
        {
            return Err(stale());
        }
        rename(
            &self.entry(source)?,
            &self.entry(&target)?,
            libc::RENAME_NOREPLACE,
        )?;
        self.entry(&target)?.parent.sync_all().map_err(error)?;
        self.observe(&target)
    }
    pub(in crate::orchestrator::operations) fn materialized(
        &self,
        record: &RecoveryRecord,
    ) -> Result<Option<LocalState>, OperatorError> {
        let target = Self::materialization_target(&record.command)?;
        if self.check_absent(&target).is_err() {
            let mut at_target = record.clone();
            at_target.command.local_path = Some(target);
            return self.published(&at_target);
        }
        if self.check(&record.local).is_ok() {
            return Ok(None);
        }
        let local = self.published(record)?;
        match local {
            Some(local)
                if local.checksum == record.remote.checksum
                    && local.size == record.remote.size
                    && local.representation
                        == Evidence::Known(crate::placeholder::LocalRepresentation::Content) =>
            {
                self.finish_materialization(&record.command, &local)
                    .map(Some)
            }
            _ => Ok(None),
        }
    }
}

impl Filesystem {
    pub(in crate::orchestrator::operations) fn migration_target(
        operation: &Operation,
    ) -> Result<PathBuf, OperatorError> {
        let source = operation.local_path.as_ref().ok_or_else(invalid)?;
        let name = operation
            .name
            .as_deref()
            .filter(|n| crate::projections::valid_name(n))
            .ok_or_else(invalid)?;
        let target = source.with_file_name(name);
        if &target == source {
            return Err(stale());
        }
        Ok(target)
    }

    pub(in crate::orchestrator::operations) fn migration_publication(
        &self,
        record: &RecoveryRecord,
    ) -> Result<Option<LocalState>, OperatorError> {
        let mut published = record.clone();
        published.command.local_path = Some(Self::migration_target(&record.command)?);
        self.published(&published)
    }

    pub(in crate::orchestrator::operations) fn migration_stage(
        &self,
        record: &RecoveryRecord,
    ) -> Result<Option<LocalState>, OperatorError> {
        let mut stage = record.clone();
        stage.command.local_path = Some(record.stage_path.clone().ok_or_else(stale)?);
        let Some(local) = self.published(&stage)? else {
            return Ok(None);
        };
        let Evidence::Known(mime) = &record.remote.mime_type else {
            return Err(stale());
        };
        let descriptor = crate::providers::google::workspace::reference(&record.identity, mime)
            .ok_or_else(stale)?;
        if local.representation
            != Evidence::Known(crate::placeholder::LocalRepresentation::NativeReference(
                Box::new(descriptor),
            ))
            || !record
                .remote
                .id
                .as_ref()
                .is_some_and(|id| crate::projections::content_matches(&local, id))
        {
            return Err(stale());
        }
        Ok(Some(local))
    }

    /// Resume only a publication attributable to this exact durable operation.
    pub(in crate::orchestrator::operations) fn migrated(
        &self,
        record: &RecoveryRecord,
        journal: Option<&dyn ExecutionJournal>,
    ) -> Result<Option<LocalState>, OperatorError> {
        self.validate_root()?;
        let target = Self::migration_target(&record.command)?;
        if self.check_absent(&target).is_ok() {
            self.check(&record.local)?;
            let stage = self.migration_stage(record)?.ok_or_else(stale)?;
            let path = stage.path.as_ref().ok_or_else(stale)?;
            let file = self.read(path)?;
            file.set_permissions(std::fs::Permissions::from_mode(0o444))
                .map_err(error)?;
            file.sync_all().map_err(error)?;
            journal.ok_or_else(stale)?.check_current()?;
            rename(
                &self.entry(path)?,
                &self.entry(&target)?,
                libc::RENAME_NOREPLACE,
            )?;
            self.entry(&target)?
                .parent
                .sync_all()
                .map_err(|e| io_error("fsync(stage parent)", e).uncertain())?;
        }
        let mut published = record.clone();
        published.command.local_path = Some(target);
        let Some(local) = self.published(&published)? else {
            return Ok(None);
        };
        if record.local_trash.is_some() && self.trashed(record).is_ok_and(|v| v.is_some()) {
            return Ok(Some(local));
        }
        self.check(&record.local)?;
        let journal = journal.ok_or_else(stale)?;
        let request = ExecuteOperationRequest {
            operation: record.command.clone(),
            execution_id: record.execution_id.clone(),
            expected_revision: None,
            identity: record.identity.clone(),
            local: record.local.clone(),
            remote: record.remote.clone(),
            completed_steps: vec![],
        };
        self.remove_to_trash(&request, Some(journal))?;
        Ok(Some(local))
    }
}
