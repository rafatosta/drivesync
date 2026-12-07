//! Admission policy for the first remote pass. This module never decides file effects.
//!
//! Both sources keep observing. Independent local-only work waits, while known remote identities,
//! correspondence collisions and ancestors required by moved items reach the ordinary Analyzer.
//! Completion means that a complete remote cohort has been assessed with current evidence; a
//! terminal attention condition releases independent local work without asserting convergence.
//! The durable scope fact is bound to the actual root incarnation. Missing facts start a pass;
//! historical item baselines are neither converted nor used to guess scope completion.
//! Deferred identities are reconstructed from fresh captures after a new epoch, including restart.
use super::*;
use crate::models::{LocalIdentity, RemoteId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    Remote,
    Reconcile(u64),
    Normal,
}
/// Deferred entries are identities, not replayable events. Fresh captures reconstruct work.
pub(super) struct InitialSync {
    pub(super) phase: Phase,
    inventory: Option<Arc<Inventory>>,
    root: Option<(crate::models::SyncRootId, LocalIdentity)>,
    cohort: BTreeSet<RemoteId>,
    paths: BTreeMap<RemoteId, crate::models::Path>,
    pub(super) persistence_failed: bool,
    settled: BTreeSet<RemoteId>,
    sealed: bool,
    pub(super) deferred: BTreeSet<SynchronizationItem>,
}
impl Default for InitialSync {
    fn default() -> Self {
        Self {
            phase: Phase::Normal,
            inventory: None,
            root: None,
            cohort: BTreeSet::new(),
            paths: BTreeMap::new(),
            persistence_failed: false,
            settled: BTreeSet::new(),
            sealed: false,
            deferred: BTreeSet::new(),
        }
    }
}
impl InitialSync {
    pub(super) fn open(
        inventory: Arc<Inventory>,
        config: &OrchestratorConfig,
    ) -> Result<Self, SynchronizationErrorKind> {
        let identity = config
            .expected_root_identity
            .clone()
            .ok_or(SynchronizationErrorKind::InvalidConfiguration)?;
        let completed = inventory
            .initial_scope(&config.sync_root_id, &identity, false)
            .map_err(|_| SynchronizationErrorKind::InventoryUnavailable)?;
        Ok(Self {
            phase: if completed {
                Phase::Normal
            } else {
                Phase::Remote
            },
            inventory: Some(inventory),
            root: Some((config.sync_root_id.clone(), identity)),
            ..Self::default()
        })
    }
    pub(super) fn admit(&mut self, file: &File, item: &SynchronizationItem) -> bool {
        if self.phase != Phase::Remote {
            return true;
        }
        if let Some(id) = file.identity.remote_id.as_ref().or(file.remote.id.as_ref()) {
            if let Some(path) = &file.local.path {
                self.paths.insert(id.clone(), path.clone());
            }
            if !self.sealed {
                self.cohort.insert(id.clone());
            }
            return true;
        }
        // Initial collisions and uncertain correspondence must reach ordinary analysis.
        if file.local.kind == Evidence::Known(crate::models::FileKind::Directory)
            && file.local.path.as_ref().is_some_and(|path| {
                self.paths
                    .values()
                    .any(|p| p != path && p.starts_with(path))
            })
        {
            return true;
        }
        if !file.association_candidates.is_empty() {
            return true;
        }
        self.deferred.insert(key(item));
        false
    }
    pub(super) fn assessed(
        &mut self,
        file: &File,
        outcome: &ProcessingOutcome,
        epoch: u64,
        blockers: &BTreeMap<SynchronizationItem, (SynchronizationItem, SynchronizationIssue)>,
    ) {
        if self.phase != Phase::Remote {
            return;
        }
        let Some(id) = file.identity.remote_id.as_ref().or(file.remote.id.as_ref()) else {
            return;
        };
        if !matches!((file.observations.local_epoch, file.observations.remote_epoch),
            (Some(local), Some(remote)) if local >= epoch && remote >= epoch)
        {
            self.settled.remove(id);
            return;
        }
        let terminal = matches!(
            outcome.decision,
            DecisionStatus::NoOp
                | DecisionStatus::Conflict
                | DecisionStatus::Unsupported
                | DecisionStatus::InvalidInput
                | DecisionStatus::Adopt
        ) || blockers.values().any(|(item, issue)| {
            item.remote_id.as_ref() == Some(id)
                && ((issue.kind == SynchronizationIssueKind::OperationFailed && !issue.retryable)
                    || matches!(
                        issue.kind,
                        SynchronizationIssueKind::RecoveryRequired
                            | SynchronizationIssueKind::TrashRecoveryRequired
                            | SynchronizationIssueKind::Unsupported(_)
                            | SynchronizationIssueKind::DeletionConfirmation
                            | SynchronizationIssueKind::AdoptionRequired
                            | SynchronizationIssueKind::TrashRefused
                    ))
        });
        let blocked = outcome.decision == DecisionStatus::Defer
            && file.observations.local_coverage == ObservationCoverage::Complete
            && file.observations.remote_coverage == ObservationCoverage::Complete
            && !file.pending_operations.iter().any(|p| {
                matches!(
                    p.state,
                    crate::inventory::models::OperationState::Pending
                        | crate::inventory::models::OperationState::Running
                        | crate::inventory::models::OperationState::AppliedUnconfirmed
                )
            })
            && blockers.values().any(|(item, issue)| {
                item.remote_id.as_ref() == Some(id)
                    && matches!(
                        issue.kind,
                        SynchronizationIssueKind::Deferred | SynchronizationIssueKind::TrashRefused
                    )
            });
        if terminal || blocked {
            self.settled.insert(id.clone());
        } else {
            self.settled.remove(id);
        }
    }
    pub(super) fn seal(&mut self, source: Source, complete: bool) {
        if source == Source::Remote && complete {
            self.sealed = true;
        }
    }
    pub(super) fn ready(&self) -> bool {
        self.phase == Phase::Remote && self.sealed && self.cohort.is_subset(&self.settled)
    }
    pub(super) fn complete(&mut self, epoch: u64) -> Result<BTreeSet<SynchronizationItem>, ()> {
        if let (Some(inventory), Some((root, identity))) = (&self.inventory, &self.root) {
            inventory
                .initial_scope(root, identity, true)
                .map_err(|_| ())?;
        }
        self.phase = Phase::Reconcile(epoch);
        Ok(std::mem::take(&mut self.deferred))
    }
    pub(super) fn observed(&mut self, epoch: u64) {
        if matches!(self.phase, Phase::Reconcile(required) if epoch >= required) {
            self.phase = Phase::Normal;
        }
    }
}
