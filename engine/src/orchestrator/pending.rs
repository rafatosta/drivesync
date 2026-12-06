//! Reconciles disposable work against current normalized candidates, retaining durable work.
//!
//! Both completed source rounds must cover the effect epoch. Their candidate union
//! includes every Inventory record, including journal/conflict/tombstone facts, not
//! just material paths. A transient wait without any current candidate or owned
//! path is obsolete irrespective of its old reason or provisional identity. Durable
//! recovery and conflict conditions are never retired by this algorithm. With
//! conditional fair delivery and stable complete evidence, superseded work vanishes
//! without a path-specific retry or a second synchronization decision maker.
use super::{key, same_item, Source};
use crate::{
    detectors::File,
    inventory::models::OperationState,
    models::{ItemId, Path, RemoteId},
    synchronization::{SynchronizationIssueKind, SynchronizationItem, SynchronizationPending},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};

/// Sent after every file from a normalized scope capture has entered the worker queue.
/// Local paths include both observed entries and locations still owned by Inventory records.
pub(crate) struct CompletedRound {
    pub source: Source,
    pub epoch: Option<u64>,
    pub retained_paths: BTreeSet<Path>,
    pub retained_items: BTreeSet<SynchronizationItem>,
}

/// Disposable waits cannot erase durable conflicts or recovery evidence.
pub(super) fn transient(kind: SynchronizationIssueKind) -> bool {
    matches!(
        kind,
        SynchronizationIssueKind::Deferred
            | SynchronizationIssueKind::DeferredFor(_)
            | SynchronizationIssueKind::PreconditionFailed
    )
}

#[derive(Default)]
pub(super) struct Reconciliation {
    local: Option<(u64, BTreeSet<Path>)>,
    remote: Option<u64>,
    local_items: Candidates,
    remote_items: Candidates,
}
impl Reconciliation {
    pub(super) fn invalidate(&mut self, source: Source) {
        match source {
            Source::Local => self.local = None,
            Source::Remote => self.remote = None,
        }
    }
    pub(super) fn complete(&mut self, round: CompletedRound) {
        match round.source {
            Source::Local => {
                self.local = round.epoch.map(|epoch| (epoch, round.retained_paths));
                self.local_items = Candidates::from(round.retained_items);
            }
            Source::Remote => {
                self.remote = round.epoch;
                self.remote_items = Candidates::from(round.retained_items);
            }
        }
    }
    pub(super) fn current(&self, epoch: u64) -> bool {
        matches!((&self.local, self.remote), (Some((local, _)), Some(remote)) if *local >= epoch && remote >= epoch)
    }
    pub(super) fn obsolete(&self, pending: &SynchronizationPending, epoch: u64) -> bool {
        let (Some((local_epoch, paths)), Some(remote_epoch)) = (&self.local, self.remote) else {
            return false;
        };
        *local_epoch >= epoch
            && remote_epoch >= epoch
            && transient(pending.issue.kind)
            && !self.local_items.contains(&pending.item)
            && !self.remote_items.contains(&pending.item)
            && (pending.item.item_id.is_some()
                || pending.item.remote_id.is_some()
                || pending
                    .item
                    .local_path
                    .as_ref()
                    .is_some_and(|path| !path.as_os_str().is_empty() && !paths.contains(path)))
    }
}

/// Identity indexes replace repeated scans of all normalized candidates. A path
/// reused by another identity cannot keep an old identified transient intent alive.
/// Building costs O(n log n); each work-membership check costs O(log n).
#[derive(Default)]
struct Candidates {
    items: BTreeSet<ItemId>,
    remotes: BTreeSet<RemoteId>,
    paths: BTreeSet<Path>,
}
impl From<BTreeSet<SynchronizationItem>> for Candidates {
    fn from(items: BTreeSet<SynchronizationItem>) -> Self {
        let mut result = Self::default();
        for item in items {
            result.items.extend(item.item_id);
            result.remotes.extend(item.remote_id);
            result.paths.extend(item.local_path);
        }
        result
    }
}
impl Candidates {
    fn contains(&self, item: &SynchronizationItem) -> bool {
        if let Some(id) = &item.item_id {
            return self.items.contains(id);
        }
        if let Some(id) = &item.remote_id {
            return self.remotes.contains(id);
        }
        item.local_path
            .as_ref()
            .is_some_and(|path| self.paths.contains(path))
    }
}

struct Failure {
    input: File,
    attempts: u32,
    retry_at: Option<Instant>,
}
/// A failed execution cannot trigger unlimited new executions on unchanged evidence.
#[derive(Default)]
pub(super) struct Retries(BTreeMap<SynchronizationItem, Failure>);
impl Retries {
    pub(super) fn contains(&self, item: &SynchronizationItem) -> bool {
        self.0.contains_key(&key(item))
    }

    pub(super) fn ready(&mut self, item: &SynchronizationItem, input: &File, now: Instant) -> bool {
        let k = key(item);
        let Some(previous) = self.0.get(&k) else {
            return true;
        };
        if !same_evidence(&previous.input, input) {
            self.0.remove(&k);
            return true;
        }
        previous.retry_at.is_some_and(|deadline| now >= deadline)
    }
    pub(super) fn failed(
        &mut self,
        item: &SynchronizationItem,
        input: &File,
        retryable: bool,
        now: Instant,
    ) {
        let k = key(item);
        let attempts = self
            .0
            .get(&k)
            .filter(|old| same_evidence(&old.input, input))
            .map_or(1, |old| old.attempts.saturating_add(1));
        let seconds = (5u64.saturating_mul(1u64 << attempts.saturating_sub(1).min(4))).min(60);
        if self.0.len() >= 4096 && !self.0.contains_key(&k) {
            self.0.pop_first();
        }
        let mut input = input.clone();
        input.pending_operations.retain(|operation| {
            matches!(
                operation.state,
                OperationState::Pending
                    | OperationState::Running
                    | OperationState::AppliedUnconfirmed
            )
        });
        input.observations.events.clear();
        self.0.insert(
            k,
            Failure {
                input,
                attempts,
                retry_at: retryable.then(|| now + Duration::from_secs(seconds)),
            },
        );
    }
    pub(super) fn resolved(&mut self, item: &SynchronizationItem) {
        self.0.retain(|old, _| !same_item(old, item));
    }
}
fn same_evidence(a: &File, b: &File) -> bool {
    // Generations, Inventory revisions and terminal journal receipts change after a failure
    // without supplying new actionable evidence. Active recovery records still invalidate it.
    a.identity == b.identity
        && a.registration_id == b.registration_id
        && a.local == b.local
        && a.remote == b.remote
        && a.baseline == b.baseline
        && a.environment == b.environment
        && a.inventory_lookup == b.inventory_lookup
        && a.initial_association_authorized == b.initial_association_authorized
        && a.prior_conflict == b.prior_conflict
        && a.association_candidates == b.association_candidates
        && a.inventory_revision.is_some() == b.inventory_revision.is_some()
        && active(a).eq(active(b))
        && a.observations.local_coverage == b.observations.local_coverage
        && a.observations.remote_coverage == b.observations.remote_coverage
}

fn active(file: &File) -> impl Iterator<Item = &crate::inventory::models::PendingOperation> {
    file.pending_operations.iter().filter(|op| {
        matches!(
            op.state,
            OperationState::Pending | OperationState::Running | OperationState::AppliedUnconfirmed
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestrator::analyzer::tests::fixture;
    #[test]
    fn transient_retries_back_off_and_changes_bypass_the_delay() {
        let mut retries = Retries::default();
        let now = Instant::now();
        let file = fixture();
        let item = SynchronizationItem {
            item_id: file.identity.item_id.clone(),
            remote_id: file.identity.remote_id.clone(),
            local_path: file.local.path.clone(),
            display_name: None,
        };
        retries.failed(&item, &file, true, now);
        assert!(!retries.ready(&item, &file, now + Duration::from_secs(4)));
        assert!(retries.ready(&item, &file, now + Duration::from_secs(5)));
        retries.failed(&item, &file, true, now + Duration::from_secs(5));
        assert!(!retries.ready(&item, &file, now + Duration::from_secs(14)));
        assert!(retries.ready(&item, &file, now + Duration::from_secs(15)));
        let mut changed = file.clone();
        changed.remote.version = crate::models::Evidence::Known(999);
        assert!(retries.ready(&item, &changed, now + Duration::from_secs(6)));
        retries.failed(&item, &changed, false, now);
        assert!(!retries.ready(&item, &changed, now + Duration::from_secs(3600)));
        retries.resolved(&item);
        assert!(retries.ready(&item, &changed, now));
    }
}

#[cfg(test)]
mod association_tests {
    use super::*;
    use crate::{
        detectors::AssociationCandidate, models::Evidence, orchestrator::analyzer::tests::fixture,
    };
    #[test]
    fn changed_counterpart_evidence_reopens_failed_association() {
        let mut file = fixture();
        let item = SynchronizationItem {
            item_id: None,
            remote_id: None,
            local_path: file.local.path.clone(),
            display_name: None,
        };
        file.association_candidates.push(AssociationCandidate {
            local: file.local.clone(),
            remote: file.remote.clone(),
            parents_correspond: Evidence::NotCollected,
        });
        let mut retries = Retries::default();
        let now = Instant::now();
        retries.failed(&item, &file, false, now);
        assert!(!retries.ready(&item, &file, now + Duration::from_secs(3600)));
        file.association_candidates[0].parents_correspond = Evidence::Known(true);
        assert!(retries.ready(&item, &file, now));
    }
}
