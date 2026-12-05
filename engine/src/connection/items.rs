//! Item views consume existing observations; they never request collection or execute work.
use super::*;
use crate::{
    sync_view::{project_items, ItemCatalog},
    EngineError, EngineErrorKind, EngineResult, SynchronizationErrorKind,
};
impl Engine {
    /// Returns all known items in a started account scope, including deferred and remote-only
    /// items. None means no session. A stopped session retains facts but makes no fresh sync claim.
    /// No provider request or filesystem scan is initiated by this read-only query.
    pub async fn item_synchronization_states(
        &self,
        account_id: AccountId,
    ) -> EngineResult<Option<ItemCatalog>> {
        let inner = self.inner.clone();
        self.runtime()
            .spawn(async move {
                let (detectors, worker) = {
                    let sessions = inner.synchronizations.lock().await;
                    let Some(session) = sessions.get(&account_id) else {
                        return Ok(None);
                    };
                    (session.detectors.clone(), session.orchestrator.clone())
                };
                let (capture_revision, mut stable, files) =
                    tokio::task::spawn_blocking(move || detectors.current_files())
                        .await
                        .map_err(|_| EngineError::new(EngineErrorKind::Internal))?
                        .map_err(|_| {
                            EngineError::new(EngineErrorKind::Synchronization(
                                SynchronizationErrorKind::InventoryUnavailable,
                            ))
                        })?;
                let root = worker.snapshot();
                let pending = worker.coordinator.item_pending();
                let epoch = worker.collection_epoch();
                let active = !worker.stopping();
                stable &= capture_revision == worker.coordinator.capture_revision();
                let changed = files
                    .iter()
                    .filter(|file| !worker.observations.guard(file).current())
                    .map(|file| file.identity.clone())
                    .collect::<Vec<_>>();
                let mut items = project_items(files, &pending, active, epoch, stable);
                for item in &mut items {
                    if changed.contains(&item.identity)
                        && item.state == crate::sync_view::ItemState::Synchronized
                    {
                        item.state = crate::sync_view::ItemState::Unverified;
                        item.reason = Some(crate::sync_view::ItemReason::Observation);
                    }
                }
                if worker
                    .coordinator
                    .initial_remote
                    .load(std::sync::atomic::Ordering::Acquire)
                {
                    for item in &mut items {
                        if item.identity.remote_id.is_none()
                            && item.state == crate::sync_view::ItemState::Waiting
                        {
                            item.reason =
                                Some(crate::sync_view::ItemReason::InitialSynchronization);
                        }
                    }
                }
                if let Some(plan) = root.work.plan.as_ref().filter(|_| active) {
                    for item in &mut items {
                        if crate::orchestrator::same_item(&plan.item, &item.item)
                            && !matches!(
                                item.state,
                                crate::sync_view::ItemState::Conflict
                                    | crate::sync_view::ItemState::Attention
                            )
                        {
                            item.state = crate::sync_view::ItemState::Synchronizing;
                            item.reason = Some(crate::sync_view::ItemReason::Work);
                        }
                    }
                }
                crate::sync_view::aggregate_folders(&mut items);
                Ok(Some(ItemCatalog {
                    account: account_id,
                    root: root.scope.root.clone(),
                    session: root.session,
                    capture_revision,
                    observed: std::time::Instant::now(),
                    stable,
                    items,
                }))
            })
            .await
            .map_err(|_| EngineError::new(EngineErrorKind::Internal))?
    }
}
