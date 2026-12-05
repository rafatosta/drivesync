//! Latest read-only evidence for cooperative invalidation, independent of queue backpressure.
//! This channel carries facts only; Analyzer remains the sole synchronization decision maker.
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
    pub(crate) fn local(&self, entries: &[LocalObservation], coverage: ObservationCoverage) {
        if coverage != ObservationCoverage::Complete {
            return;
        }
        let next = entries
            .iter()
            .filter_map(|e| e.path.clone().map(|p| (p, e.clone())))
            .collect::<BTreeMap<_, _>>();
        let mut latest = self.latest.lock().unwrap();
        if latest.local.as_ref() == Some(&next) {
            return;
        }
        latest.local = Some(next);
        drop(latest);
        self.revision.send_modify(|r| *r = r.wrapping_add(1));
    }
    pub(crate) fn remote(&self, entries: &[RemoteObservation], coverage: ObservationCoverage) {
        if coverage != ObservationCoverage::Complete {
            return;
        }
        let next = entries
            .iter()
            .filter_map(|e| e.remote_id.clone().map(|id| (id, e.clone())))
            .collect::<BTreeMap<_, _>>();
        let mut latest = self.latest.lock().unwrap();
        if latest.remote.as_ref() == Some(&next) {
            return;
        }
        latest.remote = Some(next);
        drop(latest);
        self.revision.send_modify(|r| *r = r.wrapping_add(1));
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
        Guard {
            source: self.clone(),
            path,
            local: file.local.clone(),
            remote: file.remote.clone(),
            ancestors,
        }
    }
}
#[derive(Clone)]
pub(crate) struct Guard {
    source: Arc<Observations>,
    path: Option<Path>,
    local: crate::inventory::models::LocalState,
    remote: crate::inventory::models::RemoteState,
    ancestors: Vec<(Path, LocalIdentity)>,
}
impl Guard {
    pub(crate) fn current(&self) -> bool {
        let latest = self.source.latest.lock().unwrap();
        if let Some(entries) = &latest.local {
            if self.ancestors.iter().any(|(path, id)| {
                entries
                    .get(path)
                    .is_none_or(|e| e.identity != Evidence::Known(id.clone()))
            }) {
                return false;
            }
            if let Some(path) = &self.path {
                match (self.local.state, entries.get(path)) {
                    (FileState::Absent, Some(_)) => return false,
                    (FileState::Present, Some(now)) => {
                        if self.local.identity != now.identity || self.local.kind != now.kind {
                            return false;
                        }
                        if self.local.kind != Evidence::Known(crate::models::FileKind::Directory)
                            && (self.local.size != now.size || self.local.checksum != now.checksum)
                        {
                            return false;
                        }
                    }
                    (FileState::Present, None) => return false,
                    _ => {}
                }
            }
        }
        if let (Some(entries), Some(id)) = (&latest.remote, &self.remote.id) {
            let Some(now) = entries.get(id) else {
                return self.remote.state != FileState::Present;
            };
            if self.remote.state != now.state
                || self.remote.name != now.name
                || self.remote.parents != now.parents
                || self.remote.trashed != now.trashed
                || self.remote.version != now.version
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
