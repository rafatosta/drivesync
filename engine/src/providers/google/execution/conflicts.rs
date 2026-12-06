//! Preserve divergent byte streams before applying an explicit conflict choice.
use super::*;
use std::io::{Seek, SeekFrom};
impl GoogleOperator {
    pub(super) async fn preserve_conflict(
        &self,
        r: &ExecuteOperationRequest,
        fs: &Filesystem,
        session: &GoogleSession,
    ) -> Result<(), OperatorError> {
        let Some(id) = &r.operation.conflict_id else {
            return Ok(());
        };
        let mut span = Span::start(Phase::ArchiveConflict, State::Running);
        let result = span
            .within(async {
                if fs.conflict_archived(id)? {
                    return Ok(());
                }
                if !crate::conflicts::resolvable(&r.local, &r.remote) {
                    return Err(filesystem::stale());
                }
                let remote_id = r
                    .operation
                    .remote_id
                    .as_ref()
                    .ok_or_else(filesystem::stale)?;
                let before = Box::pin(self.verify_replica_effect(r, session, remote_id)).await?;
                if !crate::conflicts::remote_matches(&normalize(&before.file), &r.remote) {
                    return Err(filesystem::stale());
                }
                fs.check(&r.local)?;
                if r.local.kind == Evidence::Known(FileKind::Directory)
                    || crate::placeholder::matches(&r.local, &r.remote)
                    || (crate::projections::workspace(&r.remote)
                        && r.remote
                            .id
                            .as_ref()
                            .is_some_and(|id| crate::projections::content_matches(&r.local, id)))
                {
                    fs.archive_location(id, &r.execution_id, &r.local, &r.remote)?;
                    let after = Box::pin(self.verify_replica_effect(r, session, remote_id)).await?;
                    if after.file.version != before.file.version {
                        return Err(filesystem::stale());
                    }
                    fs.check(&r.local)?;
                    return Ok(());
                }
                let (
                    Evidence::Known(local_hash),
                    Evidence::Known(remote_hash),
                    Evidence::Known(local_size),
                    Evidence::Known(remote_size),
                ) = (
                    &r.local.checksum,
                    &r.remote.checksum,
                    &r.local.size,
                    &r.remote.size,
                )
                else {
                    return Err(filesystem::stale());
                };
                let mut source = fs.read(r.local.path.as_deref().ok_or_else(filesystem::stale)?)?;
                fs.archive_bytes(
                    id,
                    &r.execution_id,
                    "local.bin",
                    &mut source,
                    *local_size,
                    &local_hash.value,
                )?;
                let mut download = activity::request(
                    Phase::DownloadHeaders,
                    self.client
                        .get_file_bytes(session, &FileId(remote_id.0.clone()), None),
                )
                .await
                .map_err(read_error)?;
                let mut temp = fs.temporary()?;
                receive_verified(
                    &mut download.body,
                    &mut temp,
                    *remote_size,
                    &remote_hash.value,
                )
                .await?;
                temp.seek(SeekFrom::Start(0)).map_err(filesystem::error)?;
                fs.archive_bytes(
                    id,
                    &r.execution_id,
                    "remote.bin",
                    &mut temp,
                    *remote_size,
                    &remote_hash.value,
                )?;
                let after = Box::pin(self.verify_replica_effect(r, session, remote_id)).await?;
                if after.file.version != before.file.version {
                    return Err(filesystem::stale());
                }
                fs.check(&r.local)?;
                fs.seal_conflict(
                    id,
                    &r.execution_id,
                    filesystem::conflicts::ArchiveManifest {
                        id: id.0.clone(),
                        local: r.local.clone(),
                        remote: r.remote.clone(),
                        local_hash: local_hash.value.clone(),
                        local_size: *local_size,
                        remote_hash: remote_hash.value.clone(),
                        remote_size: *remote_size,
                    },
                )
            })
            .await;
        span.result(&result);
        result
    }
}
