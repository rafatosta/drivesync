//! Latest read-only evidence for cooperative invalidation, independent of queue backpressure.
//! This channel carries facts only; Analyzer remains the sole synchronization decision maker.
//!
//! Source-local revisions order deliveries within one session. As in Lamport
//! (1978), <https://lamport.azurewebsites.net/pubs/time-clocks.pdf>, independent
//! sources are not ordered by wall clocks. A local/remote pair is only a known
//! observation horizon: it is not a causal vector clock for external writers.
use crate::{
    detectors::{
        observation::{LocalObservation, RemoteObservation},
        File, ObservationCoverage,
    },
    models::{Evidence, FileState, LocalIdentity, Path, RemoteId},
};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};
use tokio::sync::watch;

#[derive(Default)]
struct EvidenceSet {
    local: Option<BTreeMap<Path, LocalObservation>>,
    remote: Option<BTreeMap<RemoteId, RemoteObservation>>,
    local_generation: u64,
    remote_generation: u64,
    local_unknown: bool,
    remote_unknown: bool,
}
/// One current capture per source, not a second queue of synchronization operations.
pub(crate) struct Observations {
    latest: Mutex<EvidenceSet>,
    revision: watch::Sender<u64>,
}
impl Default for Observations {
    fn default() -> Self {
        Self {
            latest: Mutex::default(),
            revision: watch::channel(0).0,
        }
    }
}
impl Observations {
    /// Current remote ancestor identities for resource admission, never timestamp order.
    pub(super) fn ancestors(
        &self,
        ids: &[RemoteId],
        root: &RemoteId,
    ) -> Option<std::collections::BTreeSet<RemoteId>> {
        let latest = self.latest.lock().unwrap();
        let mut result = std::collections::BTreeSet::new();
        for id in ids {
            let mut current = id.clone();
            let mut seen = std::collections::BTreeSet::new();
            while &current != root {
                if !seen.insert(current.clone()) {
                    return None;
                }
                result.insert(current.clone());
                let entry = latest.remote.as_ref()?.get(&current)?;
                let Evidence::Known(parents) = &entry.parents else {
                    return None;
                };
                if parents.len() != 1 {
                    return None;
                }
                current = parents[0].clone();
            }
        }
        Some(result)
    }
    /// Publishes content, coverage and source revision under one lock. A skipped
    /// generation is safe here because every envelope is a full scoped capture;
    /// provider deltas are normalized by their owning observer before this boundary.
    pub(crate) fn capture(&self, capture: &crate::detectors::observation::models::ScopeCapture) {
        use crate::detectors::observation::models::CaptureEntries;
        match &capture.entries {
            CaptureEntries::Local(entries) => {
                self.publish_local(entries, capture.coverage, Some(capture.generation))
            }
            CaptureEntries::Remote(entries) => {
                self.publish_remote(entries, capture.coverage, Some(capture.generation))
            }
        }
    }
    #[cfg(test)]
    pub(crate) fn local(&self, entries: &[LocalObservation], coverage: ObservationCoverage) {
        self.publish_local(entries, coverage, None);
    }
    fn publish_local(
        &self,
        entries: &[LocalObservation],
        coverage: ObservationCoverage,
        generation: Option<u64>,
    ) {
        let next = (coverage != ObservationCoverage::Unavailable).then(|| {
            entries
                .iter()
                .filter_map(|e| e.path.clone().map(|p| (p, e.clone())))
                .collect::<BTreeMap<_, _>>()
        });
        let mut latest = self.latest.lock().unwrap();
        if generation.is_some_and(|g| g <= latest.local_generation) {
            return;
        }
        if let Some(generation) = generation {
            latest.local_generation = generation;
        }
        let unknown = coverage != ObservationCoverage::Complete;
        if latest.local == next && latest.local_unknown == unknown {
            return;
        }
        latest.local = next;
        latest.local_unknown = unknown;
        self.revision
            .send_modify(|r| *r = r.checked_add(1).expect("observation revision exhausted"));
    }
    #[cfg(test)]
    pub(crate) fn remote(&self, entries: &[RemoteObservation], coverage: ObservationCoverage) {
        self.publish_remote(entries, coverage, None);
    }
    fn publish_remote(
        &self,
        entries: &[RemoteObservation],
        coverage: ObservationCoverage,
        generation: Option<u64>,
    ) {
        let next = (coverage != ObservationCoverage::Unavailable).then(|| {
            entries
                .iter()
                .filter_map(|e| e.remote_id.clone().map(|id| (id, e.clone())))
                .collect::<BTreeMap<_, _>>()
        });
        let mut latest = self.latest.lock().unwrap();
        if generation.is_some_and(|g| g <= latest.remote_generation) {
            return;
        }
        if let Some(generation) = generation {
            latest.remote_generation = generation;
        }
        let unknown = coverage != ObservationCoverage::Complete;
        if latest.remote == next && latest.remote_unknown == unknown {
            return;
        }
        latest.remote = next;
        latest.remote_unknown = unknown;
        self.revision
            .send_modify(|r| *r = r.checked_add(1).expect("observation revision exhausted"));
    }
    pub(crate) fn guard(self: &Arc<Self>, file: &File) -> Guard {
        let latest = self.latest.lock().unwrap();
        let path = file.local.path.clone();
        let ancestors = path
            .as_ref()
            .map(|p| {
                p.ancestors()
                    .skip(1)
                    .filter_map(|p| {
                        let entry = latest.local.as_ref()?.get(p)?;
                        match &entry.identity {
                            Evidence::Known(id) => Some((p.to_path_buf(), id.clone())),
                            _ => None,
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut remote_ancestors = Vec::new();
        let mut ancestors_valid = !latest.remote_unknown;
        if let Some(entries) = &latest.remote {
            let mut pending = match &file.remote.parents {
                Evidence::Known(parents) => parents.clone(),
                _ => Vec::new(),
            };
            if let Evidence::Known(parent) = &file.environment.destination_remote_parent_id {
                pending.push(parent.clone());
            }
            let mut visited = std::collections::BTreeSet::new();
            for parent in pending {
                let mut current = parent;
                let mut chain = std::collections::BTreeSet::new();
                while current != file.environment.remote_root_id {
                    if !chain.insert(current.clone()) {
                        ancestors_valid = false;
                        break;
                    }
                    if !visited.insert(current.clone()) {
                        break;
                    }
                    let Some(entry) = entries.get(&current) else {
                        ancestors_valid = false;
                        break;
                    };
                    let Evidence::Known(parents) = &entry.parents else {
                        ancestors_valid = false;
                        break;
                    };
                    if parents.len() != 1
                        || entry.state != FileState::Present
                        || entry.trashed != Evidence::Known(false)
                    {
                        ancestors_valid = false;
                        break;
                    }
                    remote_ancestors.push(RemoteAncestor {
                        id: current,
                        name: entry.name.clone(),
                        parents: entry.parents.clone(),
                    });
                    current = parents[0].clone();
                }
            }
        }
        Guard {
            remote_ancestors,
            ancestors_valid,
            source: self.clone(),
            path,
            local: file.local.clone(),
            remote: file.remote.clone(),
            ancestors,
        }
    }
}
#[derive(Clone)]
struct RemoteAncestor {
    id: RemoteId,
    name: Evidence<String>,
    parents: Evidence<Vec<RemoteId>>,
}
#[derive(Clone)]
pub(crate) struct Guard {
    remote_ancestors: Vec<RemoteAncestor>,
    ancestors_valid: bool,
    source: Arc<Observations>,
    path: Option<Path>,
    local: crate::inventory::models::LocalState,
    remote: crate::inventory::models::RemoteState,
    ancestors: Vec<(Path, LocalIdentity)>,
}
impl Guard {
    /// Cooperative invalidation only: unknown evidence is not a contradiction.
    /// Operations must still perform their own filesystem/provider preconditions
    /// immediately before effects and confirmation. New admission is stricter.
    pub(crate) fn current(&self) -> bool {
        self.matches(true)
    }
    /// Admission may analyze current tombstones whose ancestors are already
    /// trashed. Only effect admission requires live ancestor preconditions.
    pub(super) fn observed_current(&self) -> bool {
        self.matches(false)
    }
    fn matches(&self, ancestry: bool) -> bool {
        let latest = self.source.latest.lock().unwrap();
        if (ancestry && !self.ancestors_valid)
            || (!ancestry && (latest.local_unknown || latest.remote_unknown))
        {
            return false;
        }
        if let Some(entries) = &latest.local {
            // Missing one pathname is not absence of a bound incarnation. Even
            // an ambiguous inode alias elsewhere invalidates destructive absence.
            if self.local.state == FileState::Absent
                && matches!(self.local.identity, Evidence::Known(_))
                && entries
                    .values()
                    .any(|now| now.identity == self.local.identity)
            {
                return false;
            }
            if self.ancestors.iter().any(|(path, id)| {
                entries.get(path).map_or(!latest.local_unknown, |e| {
                    changed(&Evidence::Known(id.clone()), &e.identity, ancestry)
                })
            }) {
                return false;
            }
            if let Some(path) = &self.path {
                match (self.local.state, entries.get(path)) {
                    (FileState::Absent, Some(now)) => {
                        if !matches!((&self.local.identity, &now.identity),
                            (Evidence::Known(a), Evidence::Known(b)) if a.birth_ns.is_some() && b.birth_ns.is_some() && a != b)
                        {
                            return false;
                        }
                    }
                    (FileState::Present, Some(now)) => {
                        if changed(&self.local.identity, &now.identity, ancestry)
                            || changed(&self.local.kind, &now.kind, ancestry)
                        {
                            return false;
                        }
                        if self.local.kind != Evidence::Known(crate::models::FileKind::Directory)
                            && (changed(&self.local.size, &now.size, ancestry)
                                || changed(&self.local.checksum, &now.checksum, ancestry))
                        {
                            return false;
                        }
                    }
                    (FileState::Present, None) if !latest.local_unknown => return false,
                    _ => {}
                }
            }
        }
        if let Some(entries) = latest.remote.as_ref().filter(|_| ancestry) {
            if self.remote_ancestors.iter().any(|old| {
                entries.get(&old.id).map_or(!latest.remote_unknown, |now| {
                    (matches!(now.state, FileState::Absent | FileState::OutsideScope))
                        || changed(&Evidence::Known(false), &now.trashed, true)
                        || changed(&old.name, &now.name, true)
                        || changed(&old.parents, &now.parents, true)
                })
            }) {
                return false;
            }
        }
        if let (Some(entries), Some(id)) = (&latest.remote, &self.remote.id) {
            let Some(now) = entries.get(id) else {
                return latest.remote_unknown || self.remote.state != FileState::Present;
            };
            if (self.remote.state != now.state
                && !(ancestry && matches!(now.state, FileState::Unknown | FileState::Unavailable)))
                || changed(&self.remote.name, &now.name, ancestry)
                || changed(&self.remote.parents, &now.parents, ancestry)
                || changed(&self.remote.trashed, &now.trashed, ancestry)
                || changed(&self.remote.version, &now.version, ancestry)
            {
                return false;
            }
        }
        true
    }
    /// Cancellation is requested only on changed relevant evidence, never on progress ticks.
    pub(crate) async fn invalidated(&self) {
        let mut revision = self.source.revision.subscribe();
        loop {
            if !self.current() {
                return;
            }
            if revision.changed().await.is_err() {
                return;
            }
        }
    }
}

fn changed<T: PartialEq>(before: &Evidence<T>, now: &Evidence<T>, tolerate_unknown: bool) -> bool {
    if tolerate_unknown {
        matches!((before, now), (Evidence::Known(a), Evidence::Known(b)) if a != b)
    } else {
        before != now
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detectors::observation::models::{CaptureEntries, ScopeCapture};
    #[test]
    fn partial_evidence_invalidates_only_positive_relevant_changes() {
        let file = crate::orchestrator::analyzer::tests::fixture();
        let observations = Arc::new(Observations::default());
        let mut entry = RemoteObservation {
            account_id: file.identity.account_id.clone(),
            provider_id: crate::ProviderId("google".into()),
            sync_root_id: file.identity.sync_root_id.clone(),
            state: file.remote.state,
            remote_id: file.remote.id.clone(),
            name: file.remote.name.clone(),
            parents: file.remote.parents.clone(),
            mime_type: file.remote.mime_type.clone(),
            size: file.remote.size.clone(),
            checksum: file.remote.checksum.clone(),
            version: file.remote.version.clone(),
            modified_time: file.remote.modified_time.clone(),
            trashed: file.remote.trashed.clone(),
            capabilities: file.remote.capabilities.clone(),
            observed_at: file.observations.observed_at,
            coverage: ObservationCoverage::Partial,
            page_token: None,
            event: None,
        };
        let guard = observations.guard(&file);
        observations.remote(&[entry.clone()], ObservationCoverage::Partial);
        assert!(guard.current());
        assert!(!guard.observed_current());
        entry.name = Evidence::NotCollected;
        observations.remote(&[entry.clone()], ObservationCoverage::Partial);
        assert!(
            guard.current(),
            "unknown cannot establish a concurrent rename"
        );
        entry.name = Evidence::Known("concurrent.txt".into());
        observations.remote(&[entry], ObservationCoverage::Partial);
        assert!(
            !guard.current(),
            "positive rename evidence invalidates the effect"
        );
        observations.remote(&[], ObservationCoverage::Partial);
        assert!(
            guard.current(),
            "a partial capture cannot establish absence"
        );
        observations.remote(&[], ObservationCoverage::Complete);
        assert!(!guard.current(), "a complete capture establishes absence");
    }
    #[test]
    fn incomplete_capture_blocks_new_admission_without_claiming_a_change_or_accepting_late_delivery(
    ) {
        let file = crate::orchestrator::analyzer::tests::fixture();
        let observations = Arc::new(Observations::default());
        let capture = |generation, coverage| ScopeCapture {
            account_id: file.identity.account_id.clone(),
            provider_id: crate::ProviderId("google".into()),
            sync_root_id: file.identity.sync_root_id.clone(),
            local_root: file.environment.local_root.0.clone(),
            remote_root_id: file.environment.remote_root_id.clone(),
            collect_epoch: 0,
            generation,
            coverage,
            observed_at: file.observations.observed_at,
            entries: CaptureEntries::Remote(Vec::new()),
        };
        let guard = observations.guard(&file);
        assert!(guard.current());
        observations.capture(&capture(2, ObservationCoverage::Partial));
        assert!(!guard.observed_current());
        assert!(
            guard.current(),
            "unknown is not proof that an in-flight source changed"
        );
        observations.capture(&capture(1, ObservationCoverage::Complete));
        assert!(!guard.observed_current());
        assert_eq!(observations.latest.lock().unwrap().remote_generation, 2);
    }
}
