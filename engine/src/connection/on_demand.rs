//! Public demand admission uses current scoped observations and the same account worker.
use super::*;
use crate::{
    models::{Evidence, FileState, ItemId, Path},
    placeholder::LocalRepresentation,
    synchronization::*,
};

impl Engine {
    /// Change retrieval policy without restarting the worker or evicting local content.
    /// Applications persist this choice with their existing synchronization configuration.
    pub async fn set_on_demand(&self, account_id: AccountId, enabled: bool) -> EngineResult<()> {
        let inner = self.inner.clone();
        self.runtime()
            .spawn(async move {
                let sessions = inner.synchronizations.lock().await;
                let session = sessions
                    .get(&account_id)
                    .filter(|s| !s.orchestrator.stopping())
                    .ok_or_else(|| {
                        super::synchronization::error(SynchronizationErrorKind::NotStarted)
                    })?;
                session.detectors.set_on_demand(enabled);
                session.orchestrator.set_on_demand(enabled);
                Ok(())
            })
            .await
            .map_err(|_| EngineError::new(EngineErrorKind::Internal))?
    }

    /// Materialize one associated logical item and return its confirmed absolute content path.
    /// Concurrent calls coalesce through the account worker. A caller's cancellation does not
    /// cancel an admitted durable operation. Descriptors never establish an association by themselves.
    pub async fn materialize(&self, account_id: AccountId, item_id: ItemId) -> EngineResult<Path> {
        let inner = self.inner.clone();
        self.runtime()
            .spawn(async move {
                let (detectors, worker) = {
                    let sessions = inner.synchronizations.lock().await;
                    let session = sessions
                        .get(&account_id)
                        .filter(|s| !s.orchestrator.stopping())
                        .ok_or_else(|| {
                            super::synchronization::error(SynchronizationErrorKind::NotStarted)
                        })?;
                    (session.detectors.clone(), session.orchestrator.clone())
                };
                drop(inner);
                let mut updates = worker.subscribe();
                let mut admitted = false;
                let mut _demand = None;
                let requested_at = crate::orchestrator::timestamp();
                loop {
                    if worker.stopping() {
                        return Err(super::synchronization::error(
                            SynchronizationErrorKind::Stopped,
                        ));
                    }
                    let scoped = detectors.clone();
                    let (_, stable, files) =
                        tokio::task::spawn_blocking(move || scoped.current_files())
                            .await
                            .map_err(|_| EngineError::new(EngineErrorKind::Internal))?
                            .map_err(|_| {
                                super::synchronization::error(
                                    SynchronizationErrorKind::InventoryUnavailable,
                                )
                            })?;
                    let file = files
                        .iter()
                        .find(|f| f.identity.item_id.as_ref() == Some(&item_id))
                        .ok_or_else(|| {
                            super::synchronization::error(
                                SynchronizationErrorKind::InvalidObservation,
                            )
                        })?;
                    if file.local.state == FileState::Present
                        && file.local.representation
                            == Evidence::Known(LocalRepresentation::Content)
                        && file.baseline.projection
                            == Some(crate::inventory::models::ProjectionKind::Native)
                        && file.baseline.local.as_ref().is_some_and(|old| {
                            old.identity == file.local.identity && old.path == file.local.path
                        })
                        && stable
                    {
                        return Ok(worker.config().roots.local_root.join(
                            file.local.path.as_ref().ok_or_else(|| {
                                super::synchronization::error(
                                    SynchronizationErrorKind::InvalidObservation,
                                )
                            })?,
                        ));
                    }
                    // Publication of a materialization target precedes its SQLite
                    // confirmation. While its durable intent is active, destination
                    // occupancy is an execution outcome to await, not a new refusal.
                    let publishing = file.pending_operations.iter().any(|op|
                        op.action == crate::models::OperationAction::Materialize
                            && (matches!(op.state, crate::inventory::models::OperationState::Pending
                                | crate::inventory::models::OperationState::Running)
                                || (op.state == crate::inventory::models::OperationState::AppliedUnconfirmed
                                    && op.applied_effect.as_ref().is_some_and(|effect| effect.verified))));
                    if (file.environment.projection_issue.is_some() && !publishing) || matches!(&file.remote.capabilities, Evidence::Known(c) if c.can_download == Evidence::Known(false)) {
                        return Err(super::synchronization::error(SynchronizationErrorKind::MaterializationFailed));
                    }
                    if !admitted && (file.baseline.projection == Some(crate::inventory::models::ProjectionKind::Native)
                        || file.pending_operations.iter().any(|op| op.action == crate::models::OperationAction::Materialize && matches!(op.state, crate::inventory::models::OperationState::Pending | crate::inventory::models::OperationState::Running | crate::inventory::models::OperationState::AppliedUnconfirmed))) {
                        _demand = Some(worker.demand(item_id.clone()));
                        worker.request_refresh();
                        admitted = true;
                    }
                    if !admitted {
                        let expected = crate::placeholder::for_item(
                            &file.identity,
                            &worker.config().provider_id,
                        )
                        .ok_or_else(|| {
                            super::synchronization::error(
                                SynchronizationErrorKind::InvalidObservation,
                            )
                        })?;
                        if file.local.representation
                            != Evidence::Known(LocalRepresentation::Placeholder(Box::new(expected)))
                            || file.baseline.projection
                                != Some(
                                    crate::inventory::models::ProjectionKind::RemoteOnlyShortcut,
                                )
                        {
                            return Err(super::synchronization::error(
                                SynchronizationErrorKind::InvalidObservation,
                            ));
                        }
                        _demand = Some(worker.demand(item_id.clone()));
                        detectors.request_materialization(item_id.clone());
                        worker.request_refresh();
                        admitted = true;
                    }
                    if file.pending_operations.iter().any(|op| op.action == crate::models::OperationAction::Materialize && op.updated_at.unix_millis >= requested_at.unix_millis && (op.state == crate::inventory::models::OperationState::Failed
                            || (op.state == crate::inventory::models::OperationState::AppliedUnconfirmed
                                && !op.applied_effect.as_ref().is_some_and(|effect| effect.verified)))
                        && !op.recovery_diagnostic.as_ref().is_some_and(|proof|
                            proof.outcome == crate::models::ExecutionEffect::NotApplied
                                && proof.issue == Some(crate::inventory::models::RecoveryIssue::SourceChanged))) {
                        return Err(super::synchronization::error(SynchronizationErrorKind::MaterializationFailed));
                    }
                    let status = updates.current();
                    if status.pending.as_ref().is_some_and(|p| {
                        p.item.item_id.as_ref() == Some(&item_id)
                            && p.since.unix_millis >= requested_at.unix_millis
                            && matches!(
                                p.issue.kind,
                                SynchronizationIssueKind::Conflict
                                    | SynchronizationIssueKind::Unsupported(_)
                                    | SynchronizationIssueKind::OperationFailed
                                    | SynchronizationIssueKind::RecoveryRequired
                            )
                    }) {
                        return Err(super::synchronization::error(
                            SynchronizationErrorKind::MaterializationFailed,
                        ));
                    }
                    tokio::select! {
                        _ = updates.changed() => {},
                        _ = tokio::time::sleep(std::time::Duration::from_millis(200)) => {},
                    }
                }
            })
            .await
            .map_err(|_| EngineError::new(EngineErrorKind::Internal))?
    }
}

impl Engine {
    /// Resolve a desktop activation within an active root using Inventory association and
    /// observed descriptor bytes. The filename and a caller-supplied descriptor grant no authority.
    pub async fn materialize_path(&self, path: Path) -> EngineResult<Path> {
        use std::path::Component;
        if !path.is_absolute()
            || path
                .components()
                .any(|part| matches!(part, Component::ParentDir | Component::CurDir))
        {
            return Err(super::synchronization::error(
                SynchronizationErrorKind::InvalidConfiguration,
            ));
        }
        let session = {
            let sessions = self.inner.synchronizations.lock().await;
            sessions
                .iter()
                .find_map(|(account, session)| {
                    path.strip_prefix(&session.orchestrator.config().roots.local_root)
                        .ok()
                        .map(|relative| {
                            (
                                account.clone(),
                                relative.to_owned(),
                                session.detectors.clone(),
                                session.orchestrator.clone(),
                            )
                        })
                })
                .ok_or_else(|| {
                    super::synchronization::error(SynchronizationErrorKind::NotStarted)
                })?
        };
        let (account, relative, detectors, worker) = session;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        let mut updates = worker.subscribe();
        worker.request_refresh();
        loop {
            let scoped = detectors.clone();
            let (_, stable, files) = self
                .runtime()
                .spawn_blocking(move || scoped.current_files())
                .await
                .map_err(|_| EngineError::new(EngineErrorKind::Internal))?
                .map_err(|_| {
                    super::synchronization::error(SynchronizationErrorKind::InventoryUnavailable)
                })?;
            if stable {
                if let Some(file) = files
                    .iter()
                    .find(|file| file.local.path.as_ref() == Some(&relative))
                {
                    if let Some(item) = &file.identity.item_id {
                        if matches!(
                            file.baseline.projection,
                            Some(
                                crate::inventory::models::ProjectionKind::RemoteOnlyShortcut
                                    | crate::inventory::models::ProjectionKind::Native
                            )
                        ) && matches!(
                            file.local.representation,
                            Evidence::Known(
                                LocalRepresentation::Placeholder(_) | LocalRepresentation::Content
                            )
                        ) {
                            return self.materialize(account, item.clone()).await;
                        }
                    }
                    if file.observations.local_coverage
                        == crate::detectors::ObservationCoverage::Complete
                        && file.observations.remote_coverage
                            == crate::detectors::ObservationCoverage::Complete
                    {
                        return Err(super::synchronization::error(
                            SynchronizationErrorKind::InvalidObservation,
                        ));
                    }
                }
            }
            if worker.stopping() || std::time::Instant::now() >= deadline {
                return Err(super::synchronization::error(
                    SynchronizationErrorKind::MaterializationFailed,
                ));
            }
            let _ = updates.current();
            // Public subscriptions can be awaited from any application executor.
            let wait = self.runtime().spawn(async {
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            });
            wait.await
                .map_err(|_| EngineError::new(EngineErrorKind::Internal))?;
        }
    }
}
