//! Scoped current evidence and destination resolution. No synchronization writes occur here.
use super::*;
use crate::SynchronizationProjectionIssue as ProjectionIssue;
use crate::{
    detectors::observation::models::{CaptureEntries, ScopeCapture},
    inventory::models::{InventoryScopeQuery, InventorySnapshot},
    models::{FileKind, RemoteId},
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(super) struct Captures {
    pub(super) local: Option<ScopeCapture>,
    pub(super) remote: Option<ScopeCapture>,
    pub(super) consolidated: Option<(Vec<InventorySnapshot>, Vec<File>)>,
}
impl Context {
    #[cfg(test)]
    pub(crate) fn snapshots(&self) -> Result<Vec<InventorySnapshot>, ContextError> {
        self.snapshots_with(Trace::default())
    }

    pub(super) fn snapshots_with(
        &self,
        trace: Trace<'_>,
    ) -> Result<Vec<InventorySnapshot>, ContextError> {
        let inventory_context = trace.inventory_context();
        let mut snapshots = trace
            .wait(Resource::Inventory, || {
                self.inventory.enumerate_with_context(
                    InventoryScopeQuery {
                        account_id: self.config.account_id.clone(),
                        sync_root_id: self.config.sync_root_id.clone(),
                    },
                    inventory_context.as_ref(),
                )
            })
            .map_err(|_| ContextError::InventoryUnavailable)?;
        let mut filtering = trace.batch(Work::InventoryRecords, snapshots.len());
        snapshots.retain(|snapshot| {
            let keep = !snapshot
                .local_path
                .as_deref()
                .is_some_and(crate::projections::libreoffice_lock_path);
            filtering.advance();
            keep
        });
        filtering.finish();
        let mut validating = trace.batch(Work::InventoryRecords, snapshots.len());
        for snapshot in &snapshots {
            if let Some(local) = &snapshot.baseline.local {
                if let Some(path) = &local.path {
                    validate_relative_path(path)?;
                }
                if let Evidence::Known(parent) = &local.parent {
                    validate_relative_path(parent)?;
                }
            }
            validating.advance();
        }
        validating.finish();
        Ok(snapshots)
    }

    pub(in crate::detectors) fn known_remote_ids(
        &self,
        activity: &ActivityGuard,
    ) -> Result<Vec<RemoteId>, ContextError> {
        let trace = Trace::new(activity);
        let snapshots = self.snapshots_with(trace)?;
        let mut selecting = trace.batch(Work::InventoryRecords, snapshots.len());
        let ids = snapshots
            .into_iter()
            .inspect(|_| selecting.advance())
            .filter_map(|snapshot| snapshot.identity.remote_id)
            .collect();
        selecting.finish();
        Ok(ids)
    }

    #[cfg(test)]
    pub(super) fn build_capture(&self, capture: ScopeCapture) -> Result<Vec<File>, ContextError> {
        self.build_capture_with(capture, Trace::default())
    }

    /// An empty complete round is still evidence; partial rounds replace and invalidate old facts.
    pub(super) fn build_capture_with(
        &self,
        capture: ScopeCapture,
        trace: Trace<'_>,
    ) -> Result<Vec<File>, ContextError> {
        let _timing = crate::performance::Sample::begin("context_capture");
        crate::performance::event(
            "capture",
            (
                capture.generation,
                capture.collect_epoch,
                capture.coverage,
                match &capture.entries {
                    CaptureEntries::Local(entries) => ("local", entries.len()),
                    CaptureEntries::Remote(entries) => ("remote", entries.len()),
                },
            ),
        );
        let _round = trace
            .wait(Resource::Context, || self.rounds.lock())
            .map_err(|_| ContextError::InvalidCapture)?;
        if capture.account_id != self.config.account_id
            || capture.provider_id != self.config.provider_id
            || capture.sync_root_id != self.config.sync_root_id
            || capture.local_root != self.config.local_root.0
            || capture.remote_root_id != self.config.remote_root_id
        {
            return Err(ContextError::ScopeMismatch);
        }
        let mut keys = BTreeSet::new();
        let mut validating = trace.batch(
            Work::Validate,
            match &capture.entries {
                CaptureEntries::Local(entries) => entries.len(),
                CaptureEntries::Remote(entries) => entries.len(),
            },
        );
        match &capture.entries {
            CaptureEntries::Local(entries) => {
                for entry in entries {
                    self.validate_scope(&entry.sync_root_id)?;
                    validate_local_paths(entry)?;
                    let path = entry.path.as_ref().ok_or(ContextError::InvalidCapture)?;
                    if path.as_os_str().is_empty()
                        || path
                            .components()
                            .any(|c| !matches!(c, Component::Normal(_)))
                        || (capture.coverage == ObservationCoverage::Complete
                            && entry.coverage != ObservationCoverage::Complete)
                        || entry.state != FileState::Present
                        || !keys.insert(path.clone())
                    {
                        return Err(ContextError::InvalidCapture);
                    }
                    validating.advance();
                }
            }
            CaptureEntries::Remote(entries) => {
                for entry in entries {
                    self.validate_remote_scope(entry)?;
                    let id = entry
                        .remote_id
                        .as_ref()
                        .ok_or(ContextError::InvalidCapture)?;
                    if id.0.is_empty()
                        || id == &self.config.remote_root_id
                        || (capture.coverage == ObservationCoverage::Complete
                            && entry.state == FileState::Present
                            && (!matches!(&entry.parents, Evidence::Known(parents) if parents.len() == 1)
                                || entry.trashed != Evidence::Known(false)))
                        || !keys.insert(Path::from(&id.0))
                    {
                        return Err(ContextError::InvalidCapture);
                    }
                    validating.advance();
                }
            }
        }
        validating.finish();
        let snapshots = self.snapshots_with(trace)?;
        let mut captures = trace
            .wait(Resource::Context, || self.captures.lock())
            .map_err(|_| ContextError::InvalidCapture)?;
        let previous = match &capture.entries {
            CaptureEntries::Local(_) => &mut captures.local,
            CaptureEntries::Remote(_) => &mut captures.remote,
        };
        if previous
            .as_ref()
            .is_some_and(|old| old.generation >= capture.generation)
        {
            return Err(ContextError::InvalidCapture);
        }
        let unchanged = previous
            .as_ref()
            .is_some_and(|previous| same_evidence(previous, &capture, trace));
        let epoch_changed = previous
            .as_ref()
            .is_none_or(|p| p.collect_epoch != capture.collect_epoch);
        *previous = Some(capture);
        if unchanged
            && captures
                .local
                .as_ref()
                .is_some_and(|c| c.coverage == ObservationCoverage::Complete)
            && captures
                .remote
                .as_ref()
                .is_some_and(|c| c.coverage == ObservationCoverage::Complete)
        {
            if let Some((previous, files)) = &captures.consolidated {
                if *previous == snapshots {
                    if epoch_changed {
                        self.horizon
                            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    }
                    let _sample = crate::performance::Sample::begin("context_capture_reuse");
                    return Ok(captures.republish(files.clone(), trace));
                }
            }
        }
        self.horizon
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        // Per-item cache entries from a previous generation must not survive capture invalidation.
        *trace
            .wait(Resource::Context, || self.cache.lock())
            .map_err(|_| ContextError::InvalidCapture)? = cache::Cache::default();
        let files = self.assemble(&captures, &snapshots, trace)?;
        captures.consolidated = (captures.local.is_some() && captures.remote.is_some())
            .then(|| (snapshots, files.clone()));
        Ok(files)
    }

    /// Read-only projection input. No collection, audit, dispatch or baseline write occurs.
    pub(crate) fn current_files(&self) -> Result<(u64, bool, Vec<File>), ContextError> {
        let _round = self
            .rounds
            .lock()
            .map_err(|_| ContextError::InvalidCapture)?;
        let before = self.snapshots_with(Trace::default())?;
        let captures = self
            .captures
            .lock()
            .map_err(|_| ContextError::InvalidCapture)?;
        let files = self.assemble(&captures, &before, Trace::default())?;
        let stable = before == self.snapshots_with(Trace::default())?;
        Ok((
            self.horizon.load(std::sync::atomic::Ordering::SeqCst),
            stable,
            files,
        ))
    }

    fn assemble(
        &self,
        captures: &Captures,
        snapshots: &[InventorySnapshot],
        trace: Trace<'_>,
    ) -> Result<Vec<File>, ContextError> {
        let observations = captures.observations(trace);
        let view = View::new(
            captures,
            snapshots,
            &self.config.remote_root_id,
            self.on_demand(),
            trace,
        );
        let queries = std::cell::Cell::new(0);
        let building = trace.count_lookups(&queries);
        let mut batch = building.batch(Work::Build, observations.len());
        let mut files = observations
            .into_iter()
            .map(|observation| {
                let mut file = self.build_item(observation, building)?;
                self.enrich_view(&mut file, &view);
                batch.advance();
                Ok(file)
            })
            .collect::<Result<Vec<_>, _>>()?;
        batch.finish();
        let mut identities = BTreeSet::new();
        let mut deduplicating = trace.batch(Work::Index, files.len());
        files.retain(|file| {
            let unique = file
                .identity
                .item_id
                .as_ref()
                .is_none_or(|id| identities.insert(id.clone()));
            deduplicating.advance();
            unique
        });
        deduplicating.finish();
        // Reopened Inventory records are revisited even when neither capture lists them.
        let mut revisiting = trace.batch(Work::InventoryRecords, snapshots.len());
        for snapshot in snapshots {
            revisiting.advance();
            if snapshot
                .identity
                .item_id
                .as_ref()
                .is_some_and(|id| identities.contains(id))
            {
                continue;
            }
            let mut file = File {
                identity: snapshot.identity.clone(),
                registration_id: None,
                local: {
                    let mut local = unknown_local_state();
                    local.path = snapshot.local_path.clone();
                    local
                },
                remote: unknown_remote_state(),
                baseline: snapshot.baseline.clone(),
                pending_operations: snapshot.pending_operations.clone(),
                prior_conflict: snapshot.prior_conflict.clone(),
                inventory_revision: Some(snapshot.revision),
                inventory_lookup: InventoryLookupStatus::Found,
                environment: self.config.environment(),
                initial_association_authorized: self.config.initial_association_authorized,
                association_candidates: Vec::new(),
                observations: Observations {
                    local_epoch: None,
                    remote_epoch: None,
                    remote_generation: None,
                    events: Vec::new(),
                    latest_origin: ObservationOrigin::Remote,
                    local_coverage: ObservationCoverage::Unavailable,
                    remote_coverage: ObservationCoverage::Unavailable,
                    local_generation: None,
                    remote_page_token: None,
                    observed_at: crate::detectors::observation::scanner::now(),
                },
            };
            self.enrich_view(&mut file, &view);
            files.push(file);
        }
        revisiting.finish();
        if self.config.verified_portal_root {
            // A revalidated bound slot already represents this exact local incarnation.
            // Its provisional local-only lookup is not a second conflicting item.
            let revalidated: BTreeMap<_, _> = files
                .iter()
                .filter(|file| {
                    file.identity.item_id.is_some()
                        && file.inventory_lookup == InventoryLookupStatus::Found
                        && file.environment.local_replacement == Evidence::Known(true)
                        && file.local.state == FileState::Present
                        && file
                            .local
                            .path
                            .as_ref()
                            .is_some_and(|path| view.owners.get(path) == Some(&1))
                })
                .filter_map(|file| {
                    file.local
                        .path
                        .clone()
                        .map(|path| (path, file.local.identity.clone()))
                })
                .collect();
            files.retain(|file| {
                if file.identity.item_id.is_some()
                    || file.identity.remote_id.is_some()
                    || file.inventory_lookup != InventoryLookupStatus::Ambiguous
                {
                    return true;
                }
                // Before both captures complete, the persisted records remain the
                // authoritative deferred candidates; a remount is not yet a conflict.
                if !view.local_complete || !view.remote_complete {
                    return false;
                }
                !file
                    .local
                    .path
                    .as_ref()
                    .and_then(|path| revalidated.get(path))
                    .is_some_and(|identity| identity == &file.local.identity)
            });
        }
        // A newly relocated parent's durable path must be confirmed before its descendants.
        // Otherwise a child's unmet parent precondition can repeatedly invalidate the whole batch.
        files.sort_by_key(|file| {
            (
                file.local
                    .path
                    .as_ref()
                    .map_or(usize::MAX, |p| p.components().count()),
                file.identity.item_id.is_none(),
            )
        });
        Ok(files)
    }

    pub(super) fn enrich(&self, file: &mut File, trace: Trace<'_>) -> Result<(), ContextError> {
        let captures = trace
            .wait(Resource::Context, || self.captures.lock())
            .map_err(|_| ContextError::InvalidCapture)?;
        if captures.local.is_none() && captures.remote.is_none() {
            return Ok(());
        }
        let snapshots = self.snapshots_with(trace)?;
        let view = View::new(
            &captures,
            &snapshots,
            &self.config.remote_root_id,
            self.on_demand(),
            trace,
        );
        self.enrich_view(file, &view);
        Ok(())
    }

    fn enrich_view(&self, file: &mut File, view: &View<'_>) {
        file.environment.on_demand = self.on_demand();
        file.environment.materialize = file
            .identity
            .item_id
            .as_ref()
            .is_some_and(|id| self.materializations.lock().unwrap().contains(id))
            || file
                .pending_operations
                .iter()
                .rev()
                .find(|op| op.action == crate::models::OperationAction::Materialize)
                .is_some_and(|op| op.state != crate::inventory::models::OperationState::Confirmed);
        let captures = view.captures;
        let local = &view.local;
        let remote = &view.remote;
        let local_complete = view.local_complete;
        let remote_complete = view.remote_complete;
        if let Some(capture) = &captures.local {
            file.observations.observed_at = capture.observed_at;
            file.observations.local_generation = Some(capture.generation);
            file.observations.local_epoch = Some(capture.collect_epoch);
            file.observations.local_coverage = capture.coverage;
            file.environment.local_root_available =
                capture.coverage != ObservationCoverage::Unavailable;
        }
        if let Some(capture) = &captures.remote {
            file.observations.remote_coverage = capture.coverage;
            file.observations.remote_generation = Some(capture.generation);
            file.observations.remote_epoch = Some(capture.collect_epoch);
            file.environment.remote_available =
                capture.coverage != ObservationCoverage::Unavailable;
        }
        file.environment.local_replacement = Evidence::NotCollected;
        if file.identity.item_id.is_some() {
            if let Some(capture) = &captures.remote {
                file.remote = file
                    .identity
                    .remote_id
                    .as_ref()
                    .and_then(|id| remote.get(id))
                    .map(|entry| remote_state((*entry).clone()))
                    .unwrap_or_else(unknown_remote_state);
                if capture.coverage == ObservationCoverage::Unavailable {
                    file.remote = unknown_remote_state();
                    file.remote.state = FileState::Unavailable;
                }
            }
            if let Some(capture) = &captures.local {
                let registered = file.baseline.local.as_ref().and_then(|s| s.path.as_ref());
                let path = file.local.path.as_ref().or(registered).cloned();
                // An incarnation may move only once in a complete scope, with no other owner.
                let moved = if local_complete && remote_complete {
                    view.locate(&file.identity.local_identity).filter(|entry| {
                        entry.path != path
                            && !path.as_ref().is_some_and(|p| local.contains_key(p))
                            && entry
                                .path
                                .as_ref()
                                .is_some_and(|p| !view.owners.contains_key(p))
                    })
                } else {
                    None
                };
                file.local = unknown_local_state();
                if let Some(entry) = moved {
                    file.local = local_state(entry.clone());
                } else if let Some(path) = path {
                    if let Some(entry) = local.get(&path) {
                        // A reused path is not sufficient to attach a replacement inode to this item.
                        if matches!((&entry.identity, &file.identity.local_identity), (Evidence::Known(a), Evidence::Known(b)) if a == b)
                        {
                            file.local = local_state((*entry).clone());
                        } else if local_complete && remote_complete
                            && file.baseline.local.as_ref().is_some_and(|old| old.state == FileState::Absent)
                            && file.baseline.remote.as_ref().is_some_and(|old|
                                old.state == FileState::Absent && old.trashed == Evidence::Known(true)
                                    && crate::conflicts::remote_matches(old, &file.remote))
                            && matches!((&entry.identity, &file.identity.local_identity),
                                (Evidence::Known(a), Evidence::Known(b)) if a.birth_ns.is_some() && b.birth_ns.is_some() && a != b)
                            && !local.values().any(|e| e.identity == file.identity.local_identity)
                        {
                            // The historical incarnation is still absent even
                            // though another incarnation now occupies its path.
                            file.local = file.baseline.local.clone().unwrap();
                        } else if self.config.verified_portal_root
                            && local_complete && remote_complete
                            && file.baseline.state == crate::inventory::models::BaselineState::Synced
                            && file.baseline.local.as_ref().zip(file.baseline.remote.as_ref())
                                .is_some_and(|(old_local, old_remote)| {
                                    let current = local_state((*entry).clone());
                                    crate::evidence::portal_directory_slot(&current, old_local, &file.remote, old_remote)
                                        || crate::evidence::portal_reference_slot(&current, old_local, &file.remote, old_remote, &file.identity)
                                        || crate::evidence::portal_placeholder_slot(&current, old_local, &file.remote, old_remote, &file.identity)
                                })
                            && view.owners.get(&path) == Some(&1)
                            && !file.pending_operations.iter().any(|operation| matches!(operation.state,
                                crate::inventory::models::OperationState::Pending | crate::inventory::models::OperationState::Running | crate::inventory::models::OperationState::AppliedUnconfirmed))
                            && !local.values().any(|current| current.identity == file.identity.local_identity)
                            && matches!(&entry.identity, Evidence::Known(_))
                            && local.values().filter(|current| current.identity == entry.identity).count() == 1
                        {
                            file.local = local_state((*entry).clone());
                            file.environment.local_replacement = Evidence::Known(true);
                        } else if local_complete
                            && remote_complete
                            && file.baseline.state
                                == crate::inventory::models::BaselineState::Synced
                            && entry.kind == Evidence::Known(FileKind::Regular)
                            && file.baseline.local.as_ref().is_some_and(|old| {
                                old.kind == entry.kind && old.path.as_ref() == Some(&path)
                                    && old.representation == Evidence::Known(crate::placeholder::LocalRepresentation::Content)
                                    && entry.representation == old.representation
                            })
                            && file.baseline.remote.as_ref().is_some_and(|old| {
                                old.id == file.identity.remote_id
                                    && (crate::evidence::unchanged_binary(&file.remote, old)
                                        || (file.remote.state==FileState::Present
                                            && file.baseline.local.as_ref().is_some_and(|old_local|
                                                matches!((&old_local.checksum,&entry.checksum,&old.checksum,&file.remote.checksum),
                                                    (Evidence::Known(a),Evidence::Known(b),Evidence::Known(c),Evidence::Known(d)) if a!=b && c!=d))))
                            })
                            && !identity_key(&file.identity.local_identity)
                                .is_some_and(|key| view.local_identities.contains(&key))
                            && local
                                .values()
                                .filter(|e| e.identity == entry.identity)
                                .count()
                                == 1
                        {
                            // The persisted synchronized slot binds this edit; inode reuse alone never does.
                            file.local = local_state((*entry).clone());
                            file.environment.local_replacement = Evidence::Known(true);
                        }
                    } else if local_complete
                        && !identity_key(&file.identity.local_identity)
                            .is_some_and(|key| view.local_identities.contains(&key))
                    {
                        if let Some(old) = &file.baseline.local {
                            file.local = old.clone();
                        }
                        file.local.state = FileState::Absent;
                        file.local.path = Some(path);
                    }
                }
                if capture.coverage == ObservationCoverage::Unavailable {
                    file.local.state = FileState::Unavailable;
                }
            }
        }
        let associated = |id: &RemoteId| view.associated.get(id).cloned();
        // Destination evidence is rebuilt from this pair of rounds, never carried across failure.
        file.environment.destination_local_parent = Evidence::NotCollected;
        file.environment.destination_remote_parent_id = Evidence::NotCollected;
        file.environment.remote_move_cycle = Evidence::NotCollected;
        file.environment.destination_remote_matches = Evidence::NotCollected;
        file.environment.destination_remote_names = Evidence::NotCollected;
        file.environment.destination_remote_associations = Evidence::NotCollected;
        file.environment.destination_local_names = Evidence::NotCollected;
        file.environment.destination_local_occupied = Evidence::NotCollected;
        if let (Evidence::Known(parents), Evidence::Known(name)) =
            (&file.remote.parents, &file.remote.name)
        {
            if parents.len() == 1 && valid_name(name) {
                if file.remote.state == FileState::Absent
                    && file.remote.trashed == Evidence::Known(true)
                {
                    // An explicit trash probe establishes this item's parent independently of
                    // unrelated inaccessible IDs. It never establishes a free destination.
                    if let Some(parent) = associated(&parents[0]).filter(|_| {
                        captures
                            .remote
                            .as_ref()
                            .is_some_and(|c| c.coverage == ObservationCoverage::Complete)
                    }) {
                        file.environment.destination_local_parent = Evidence::Known(parent);
                    }
                }
                let projected_name = match &file.remote.mime_type {
                    Evidence::Known(_) => file
                        .remote
                        .id
                        .as_ref()
                        .and_then(|id| view.names.get(id))
                        .cloned(),
                    _ => None,
                };
                let Some(projected_name) = projected_name else {
                    file.environment.projection_issue = Some(ProjectionIssue::InvalidRemoteName);
                    return;
                };
                let collisions = view
                    .matches
                    .get(&(parents[0].clone(), name.clone()))
                    .cloned()
                    .unwrap_or_default();
                if remote_complete {
                    file.environment.destination_remote_matches =
                        Evidence::Known(collisions.clone());
                    if let Some((names, associations)) = view.siblings.get(&parents[0]) {
                        file.environment.destination_remote_names = Evidence::Known(names.clone());
                        file.environment.destination_remote_associations =
                            Evidence::Known(associations.clone());
                    }
                    if let Some(parent) = associated(&parents[0]) {
                        file.environment.destination_local_parent = Evidence::Known(parent.clone());
                        if local_complete {
                            file.environment.destination_local_names = Evidence::Known(
                                view.local_names.get(&parent).cloned().unwrap_or_default(),
                            );
                        }
                    }
                }
                if let Some(parent) = associated(&parents[0]).filter(|_| {
                    remote_complete
                        && collisions.len() == 1
                        && view
                            .projected_matches
                            .get(&(parents[0].clone(), projected_name.clone()))
                            .is_some_and(|ids| ids.len() == 1)
                }) {
                    let destination = parent.join(&projected_name);
                    file.environment.destination_local_parent = Evidence::Known(parent);
                    if local_complete {
                        file.environment.destination_local_occupied =
                            Evidence::Known(local.contains_key(&destination));
                        if !local.contains_key(&destination)
                            && (file.identity.item_id.is_none()
                                || (file.baseline.state
                                    == crate::inventory::models::BaselineState::NeverSynced
                                    && !matches!(file.identity.local_identity, Evidence::Known(_))))
                        {
                            file.local.state = FileState::Absent;
                            file.local.path = Some(destination.clone());
                            file.local.name = Evidence::Known(projected_name.clone());
                            file.local.parent =
                                Evidence::Known(destination.parent().unwrap().to_path_buf());
                            file.environment.destination_remote_parent_id =
                                Evidence::Known(parents[0].clone());
                        }
                    }
                }
            }
        }
        if let (Evidence::Known(parent), Evidence::Known(name)) =
            (&file.local.parent, &file.local.name)
        {
            let destination = if parent.as_os_str().is_empty() {
                Some(self.config.remote_root_id.clone())
            } else {
                let ids = view.local_parents.get(parent).cloned().unwrap_or_default();
                if ids.len() == 1 {
                    ids.into_iter().next()
                } else {
                    None
                }
            };
            if let Some(parent_id) = destination {
                file.environment.destination_remote_parent_id = Evidence::Known(parent_id.clone());
                if remote_complete {
                    // A derived local filename is not the provider's document name.
                    let placeholder_name = matches!(
                        file.local.representation,
                        Evidence::Known(crate::placeholder::LocalRepresentation::Placeholder(_))
                    ) || (file.environment.on_demand
                        && file.local.state == FileState::Absent
                        && matches!(&file.remote.mime_type, Evidence::Known(mime) if crate::providers::kind(mime) == crate::providers::RemoteKind::Binary));
                    let destination_name = if placeholder_name {
                        name.strip_suffix(".dsync").unwrap_or(name)
                    } else if crate::projections::workspace(&file.remote) {
                        match &file.remote.mime_type {
                            Evidence::Known(mime) => {
                                crate::providers::google::workspace::logical_name(name, mime)
                                    .unwrap_or(name)
                            }
                            _ => name,
                        }
                    } else {
                        name
                    };
                    let matches = view
                        .matches
                        .get(&(parent_id.clone(), destination_name.to_owned()))
                        .cloned()
                        .unwrap_or_default();
                    if matches.is_empty()
                        && file.identity.remote_id.is_none()
                        && file.baseline.state
                            == crate::inventory::models::BaselineState::NeverSynced
                    {
                        file.remote.state = FileState::Absent;
                        file.remote.name = Evidence::Known(name.clone());
                        file.remote.parents = Evidence::Known(vec![parent_id.clone()]);
                        file.environment.destination_local_parent = Evidence::Known(parent.clone());
                    }
                    file.environment.destination_remote_matches = Evidence::Known(matches);
                }
            }
        }
        if file.local.kind == Evidence::Known(FileKind::Directory) {
            if let (Some(id), Evidence::Known(parent)) = (
                &file.identity.remote_id,
                &file.environment.destination_remote_parent_id,
            ) {
                file.environment.remote_move_cycle =
                    view.move_cycle(id, parent, &self.config.remote_root_id);
            }
        }
        // A source tree can disappear with all of its parents. Retain a verified
        // historical parent only for a synchronized, completely observed local absence.
        // Internal parent moves and active/ambiguous associations remain ineligible.
        if file.local.state == FileState::Absent
            && local_complete
            && remote_complete
            && file.baseline.state == crate::inventory::models::BaselineState::Synced
            && file.environment.destination_local_parent == Evidence::NotCollected
        {
            if let (Evidence::Known(parent), Evidence::Known(parents)) =
                (&file.local.parent, &file.remote.parents)
            {
                if parents.len() == 1
                    && !parent.as_os_str().is_empty()
                    && !view.local.contains_key(parent)
                {
                    let matches: Vec<_> = view
                        .snapshots
                        .iter()
                        .filter(|snapshot| {
                            snapshot.identity.remote_id.as_ref() == Some(&parents[0])
                                && snapshot.local_path.as_ref() == Some(parent)
                        })
                        .collect();
                    if let [snapshot] = matches.as_slice() {
                        if snapshot.baseline.state == crate::inventory::models::BaselineState::Synced
                            && snapshot.baseline.local.as_ref().is_some_and(|local| local.state == FileState::Present
                                && local.kind == Evidence::Known(FileKind::Directory)
                                && local.identity == snapshot.identity.local_identity)
                            && matches!(snapshot.identity.local_identity, Evidence::Known(_))
                            && !view.local.values().any(|entry| entry.identity == snapshot.identity.local_identity)
                            && !snapshot.pending_operations.iter().any(|op| matches!(op.state,
                                crate::inventory::models::OperationState::Pending | crate::inventory::models::OperationState::Running | crate::inventory::models::OperationState::AppliedUnconfirmed))
                            && view.remote.get(&parents[0]).is_some_and(|remote| remote.state == FileState::Present && remote.trashed == Evidence::Known(false)) {
                            file.environment.destination_local_parent = Evidence::Known(parent.clone());
                            file.environment.destination_remote_parent_id = Evidence::Known(parents[0].clone());
                        }
                    }
                }
            }
        }
        // Provider trash can hide an entire parent chain. Its previously confirmed
        // association remains valid for a present local replica, never a new destination.
        if file.remote.state == FileState::Absent
            && file.remote.trashed == Evidence::Known(true)
            && file.local.state == FileState::Present
            && local_complete
            && remote_complete
            && file.environment.destination_local_parent == Evidence::NotCollected
        {
            if let (Evidence::Known(parent), Evidence::Known(parents)) =
                (&file.local.parent, &file.remote.parents)
            {
                if parents.len() == 1 && !parent.as_os_str().is_empty() {
                    let candidates: Vec<_> = view
                        .snapshots
                        .iter()
                        .filter(|s| {
                            s.identity.remote_id.as_ref() == Some(&parents[0])
                                && s.local_path.as_ref() == Some(parent)
                        })
                        .collect();
                    if let [snapshot] = candidates.as_slice() {
                        if snapshot.baseline.state == crate::inventory::models::BaselineState::Synced
                            && snapshot.baseline.local.as_ref().is_some_and(|local| local.state == FileState::Present && local.kind == Evidence::Known(FileKind::Directory) && local.identity == snapshot.identity.local_identity)
                            && matches!(snapshot.identity.local_identity, Evidence::Known(_))
                            && view.local.get(parent).is_some_and(|local| local.identity == snapshot.identity.local_identity)
                            && !snapshot.pending_operations.iter().any(|op| matches!(op.state, crate::inventory::models::OperationState::Pending | crate::inventory::models::OperationState::Running | crate::inventory::models::OperationState::AppliedUnconfirmed))
                            && view.remote.get(&parents[0]).is_some_and(|remote| remote.state == FileState::Absent && remote.trashed == Evidence::Known(true))
                        {
                            file.environment.destination_local_parent = Evidence::Known(parent.clone());
                            file.environment.destination_remote_parent_id = Evidence::Known(parents[0].clone());
                        }
                    }
                }
            }
        }
        file.environment.trash_tree_safe = if file.local.kind
            != Evidence::Known(FileKind::Directory)
        {
            Evidence::NotApplicable
        } else if local_complete && remote_complete {
            let path = file.local.path.as_ref();
            let id = file.identity.remote_id.as_ref();
            Evidence::Known(!view.local.keys().any(|p| path.is_some_and(|root| p != root && p.starts_with(root)))
                && !view.remote.iter().any(|(child_id, r)| matches!(&r.parents, Evidence::Known(parents) if id.is_some_and(|id| parents.contains(id)))
                    && !view.snapshots.iter().any(|s| s.identity.remote_id.as_ref() == Some(child_id) && view.retired_tombstone(s)))
                && !view.snapshots.iter().any(|s| s.identity.item_id != file.identity.item_id && !view.retired_tombstone(s) && (
                    s.local_path.as_ref().is_some_and(|p| path.is_some_and(|root| p != root && p.starts_with(root)))
                    || s.baseline.remote.as_ref().is_some_and(|r| matches!(&r.parents, Evidence::Known(parents) if id.is_some_and(|id| parents.contains(id)))))))
        } else {
            Evidence::NotCollected
        };
        self.projection_policy(file, view);
        // Project names through the captured tree only to gather candidates. Duplicate projections
        // remain multiple candidates, without merging sides or granting adoption permission.
        file.association_candidates.clear();
        let projected = file
            .remote
            .id
            .as_ref()
            .and_then(|id| view.projected.get(id));
        let paths: BTreeSet<_> = file.local.path.iter().chain(projected).collect();
        for path in paths {
            if let (Some(local_entry), Some(entries)) = (local.get(path), view.candidates.get(path))
            {
                file.association_candidates
                    .extend(entries.iter().map(|entry| AssociationCandidate {
                        local: local_state((*local_entry).clone()),
                        remote: remote_state((*entry).clone()),
                        parents_correspond: match (&local_entry.parent, &entry.parents) {
                            (Evidence::Known(local_parent), Evidence::Known(remote_parents))
                                if remote_parents.len() == 1
                                    && view.associated.get(&remote_parents[0])
                                        == Some(local_parent) =>
                            {
                                Evidence::Known(true)
                            }
                            _ => Evidence::NotCollected,
                        },
                    }));
            }
        }
    }
    fn projection_policy(&self, file: &mut File, view: &View<'_>) {
        use crate::projections;
        use crate::providers::{kind, RemoteKind};
        file.environment.projection_issue = None;
        let materialization_collision = file.baseline.projection
            == Some(crate::inventory::models::ProjectionKind::RemoteOnlyShortcut)
            && file
                .local
                .path
                .as_ref()
                .and_then(|path| crate::placeholder::content_path(path).ok())
                .is_some_and(|target| view.local.contains_key(&target));
        let occupied_initial_content = file.environment.on_demand
            && file.baseline.state == crate::inventory::models::BaselineState::NeverSynced
            && matches!(&file.remote.mime_type, Evidence::Known(mime) if kind(mime) == RemoteKind::Binary)
            && file
                .remote
                .id
                .as_ref()
                .and_then(|id| view.projected.get(id))
                .and_then(|path| crate::placeholder::content_path(path).ok())
                .is_some_and(|path| view.local.contains_key(&path));
        let reason = if materialization_collision || occupied_initial_content {
            Some(ProjectionIssue::NameCollision)
        } else if file.local.state == FileState::Present
            && !matches!(
                file.local.kind,
                Evidence::Known(FileKind::Regular | FileKind::Directory)
            )
        {
            Some(ProjectionIssue::SpecialLocalFile)
        } else if file.local.state == FileState::Present
            && !matches!(&file.local.name,Evidence::Known(n) if projections::valid_name(n))
        {
            Some(ProjectionIssue::InvalidLocalName)
        } else if let (Evidence::Known(name), Evidence::Known(mime)) =
            (&file.remote.name, &file.remote.mime_type)
        {
            let projected = file
                .remote
                .id
                .as_ref()
                .and_then(|id| view.names.get(id))
                .cloned();
            if projected.is_none() {
                Some(ProjectionIssue::InvalidRemoteName)
            } else if kind(mime) == RemoteKind::RemoteShortcut {
                Some(ProjectionIssue::DriveShortcut)
            } else if kind(mime) == RemoteKind::Unsupported {
                Some(ProjectionIssue::UnsupportedDriveType)
            } else if let Evidence::Known(parents) = &file.remote.parents {
                if parents.len() == 1
                    && (view
                        .matches
                        .get(&(parents[0].clone(), name.clone()))
                        .is_some_and(|ids| ids.len() > 1)
                        || projected.as_ref().is_some_and(|projected| {
                            view.projected_matches
                                .get(&(parents[0].clone(), projected.clone()))
                                .is_some_and(|ids| ids.len() > 1)
                        }))
                {
                    Some(ProjectionIssue::NameCollision)
                } else if kind(mime) == RemoteKind::Workspace
                    && file.baseline.state != crate::inventory::models::BaselineState::Synced
                    && (file.local.state == FileState::Present
                        || file.environment.destination_local_occupied == Evidence::Known(true))
                {
                    Some(ProjectionIssue::OccupiedWorkspacePath)
                } else if kind(mime) == RemoteKind::Binary
                    && !file.environment.on_demand
                    && file.baseline.projection
                        != Some(crate::inventory::models::ProjectionKind::RemoteOnlyShortcut)
                    && file.remote.state == FileState::Present
                    && (!matches!(&file.remote.checksum,Evidence::Known(h) if crate::providers::valid_checksum(h))
                        || !matches!(file.remote.size, Evidence::Known(_)))
                {
                    Some(ProjectionIssue::MissingRemoteContentEvidence)
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };
        file.environment.projection_issue = reason;
        if file.environment.projection_issue.is_none()
            && file.identity.remote_id.is_none()
            && file.local.state == FileState::Present
        {
            if let (Evidence::Known(parent), Evidence::Known(name)) = (
                &file.environment.destination_remote_parent_id,
                &file.local.name,
            ) {
                if view.projected_matches.get(&(parent.clone(),name.clone())).is_some_and(|ids|ids.iter().any(|id|view.remote.get(id).is_some_and(|r|matches!(&r.mime_type,Evidence::Known(m) if kind(m)==RemoteKind::Workspace))))
                    || view.matches.get(&(parent.clone(),name.clone())).is_some_and(|ids|ids.iter().any(|id|view.remote.get(id).is_some_and(|r|matches!(&r.mime_type,Evidence::Known(m) if kind(m)==RemoteKind::Workspace)))) {
                    // One Workspace document and an unassociated local slot do not
                    // establish duplicate remote names. Preserve the local file for review.
                    file.environment.projection_issue=Some(ProjectionIssue::OccupiedWorkspacePath);
                }
            }
        }
    }
}
type IdentityKey = (u64, u64, Option<u64>);
fn identity_key(identity: &Evidence<crate::models::LocalIdentity>) -> Option<IdentityKey> {
    match identity {
        Evidence::Known(id) => Some((id.device_id, id.inode, id.mount_id)),
        _ => None,
    }
}
/// Derived once per round. These indexes accelerate reads without introducing identity claims.
struct View<'a> {
    names: BTreeMap<RemoteId, String>,
    snapshots: &'a [InventorySnapshot],
    captures: &'a Captures,
    local: BTreeMap<Path, &'a LocalObservation>,
    remote: BTreeMap<RemoteId, &'a RemoteObservation>,
    siblings: BTreeMap<RemoteId, (Vec<String>, Vec<RemoteId>)>,
    local_names: BTreeMap<Path, Vec<String>>,
    associated: BTreeMap<RemoteId, Path>,
    local_parents: BTreeMap<Path, Vec<RemoteId>>,
    matches: BTreeMap<(RemoteId, String), Vec<RemoteId>>,
    projected: BTreeMap<RemoteId, Path>,
    candidates: BTreeMap<Path, Vec<&'a RemoteObservation>>,
    projected_matches: BTreeMap<(RemoteId, String), Vec<RemoteId>>,
    local_identities: BTreeSet<IdentityKey>,
    incarnations: BTreeMap<IdentityKey, Vec<&'a LocalObservation>>,
    owners: BTreeMap<Path, usize>,
    persisted_identities: BTreeMap<(IdentityKey, Option<u128>), usize>,
    local_complete: bool,
    remote_complete: bool,
}
impl<'a> View<'a> {
    /// A proposed edge is cyclic iff its destination reaches its source. Captures
    /// supply single-parent identities; an incomplete or cyclic chain stays unknown.
    /// Uses the same acyclicity invariant/reference as [`projected_paths`]; this
    /// read-only fact leaves the synchronization decision to Analyzer.
    /// O(depth log depth) time and O(depth) space, with no wall-clock assumptions.
    fn move_cycle(&self, source: &RemoteId, target: &RemoteId, root: &RemoteId) -> Evidence<bool> {
        if !self.remote_complete {
            return Evidence::NotCollected;
        }
        let mut next = target;
        let mut seen = BTreeSet::new();
        loop {
            if next == source {
                return Evidence::Known(true);
            }
            if next == root {
                return Evidence::Known(false);
            }
            if !seen.insert(next) {
                return Evidence::Unavailable;
            }
            let Some(entry) = self.remote.get(next) else {
                return Evidence::NotCollected;
            };
            if entry.state != FileState::Present || entry.trashed != Evidence::Known(false) {
                return Evidence::NotCollected;
            }
            let Evidence::Known(parents) = &entry.parents else {
                return Evidence::NotCollected;
            };
            if parents.len() != 1 {
                return Evidence::NotCollected;
            }
            next = &parents[0];
        }
    }

    /// History is not an active descendant only when both complete captures still prove
    /// its confirmed trash baseline. Unknown effects, conflicts, restored identities and
    /// reused paths remain blockers. Mere absence or tombstone age is never sufficient.
    fn retired_tombstone(&self, snapshot: &InventorySnapshot) -> bool {
        if !self.local_complete || !self.remote_complete || !snapshot.confirmed_trash_tombstone() {
            return false;
        }
        let (Some(local), Some(remote), Some(id)) = (
            &snapshot.baseline.local,
            &snapshot.baseline.remote,
            &snapshot.identity.remote_id,
        ) else {
            return false;
        };
        local.state == FileState::Absent
            && remote.state == FileState::Absent
            && remote.trashed == Evidence::Known(true)
            && snapshot
                .local_path
                .as_ref()
                .is_some_and(|p| !self.local.contains_key(p))
            && !self
                .local
                .values()
                .any(|l| l.identity == snapshot.identity.local_identity)
            && self.remote.get(id).is_some_and(|r| {
                let mut current = remote_state((*r).clone());
                // Trashing a Google ancestor can advance an already-trashed child's
                // revision. Only unchanged retained identity, structure and content
                // may remain retired; restored or changed descendants still block.
                if !matches!((&current.version, &remote.version),
                    (Evidence::Known(now), Evidence::Known(previous))
                    if crate::providers::valid_revision(*previous)
                        && !crate::providers::revision_order(*now, *previous).is_lt())
                {
                    return false;
                }
                current.version = remote.version.clone();
                crate::conflicts::remote_matches(remote, &current)
            })
    }

    fn locate(
        &self,
        identity: &Evidence<crate::models::LocalIdentity>,
    ) -> Option<&'a LocalObservation> {
        let Evidence::Known(id) = identity else {
            return None;
        };
        if id.birth_ns.is_none()
            || self
                .persisted_identities
                .get(&(identity_key(identity)?, id.birth_ns))
                != Some(&1)
        {
            return None;
        }
        let mut entries = self
            .incarnations
            .get(&identity_key(identity)?)?
            .iter()
            .filter(|entry| &entry.identity == identity);
        let entry = *entries.next()?;
        entries.next().is_none().then_some(entry)
    }

    fn new(
        captures: &'a Captures,
        snapshots: &'a [InventorySnapshot],
        root: &RemoteId,
        on_demand: bool,
        trace: Trace<'_>,
    ) -> Self {
        let local = captures.locals(trace);
        let remote = captures.remotes(trace);
        let local_complete = captures
            .local
            .as_ref()
            .is_some_and(|c| c.coverage == ObservationCoverage::Complete);
        let remote_complete = captures
            .remote
            .as_ref()
            .is_some_and(|c| c.coverage == ObservationCoverage::Complete)
            && remote
                .values()
                .all(|entry| !matches!(entry.state, FileState::Unknown | FileState::Unavailable))
            && snapshots
                .iter()
                .filter_map(|snapshot| snapshot.identity.remote_id.as_ref())
                .all(|id| remote.contains_key(id));
        let mut local_indexes = trace.batch(Work::Index, local.len() * 2);
        let local_identities = local
            .values()
            .inspect(|_| local_indexes.advance())
            .filter_map(|entry| identity_key(&entry.identity))
            .collect();
        let mut incarnations: BTreeMap<IdentityKey, Vec<&LocalObservation>> = BTreeMap::new();
        for entry in local.values() {
            local_indexes.advance();
            if let Some(key) = identity_key(&entry.identity) {
                incarnations.entry(key).or_default().push(*entry);
            }
        }
        local_indexes.finish();
        let mut local_names: BTreeMap<Path, Vec<String>> = BTreeMap::new();
        for path in local.keys() {
            if let (Some(parent), Some(name)) = (
                path.parent(),
                path.file_name().and_then(|name| name.to_str()),
            ) {
                local_names
                    .entry(parent.to_path_buf())
                    .or_default()
                    .push(name.to_owned());
            }
        }
        for names in local_names.values_mut() {
            names.sort();
            names.dedup();
        }
        let mut inventory_indexes = trace.batch(Work::Index, snapshots.len() * 2);
        let mut owners = BTreeMap::new();
        let mut persisted_identities = BTreeMap::new();
        let mut inventory_associations = BTreeSet::new();
        for snapshot in snapshots {
            inventory_indexes.advance();
            if let Some(path) = snapshot
                .local_path
                .as_ref()
                .filter(|_| !snapshot.confirmed_trash_tombstone())
            {
                *owners.entry(path.clone()).or_insert(0) += 1;
            }
            if let Some(key) = identity_key(&snapshot.identity.local_identity) {
                if let Evidence::Known(identity) = &snapshot.identity.local_identity {
                    *persisted_identities
                        .entry((key, identity.birth_ns))
                        .or_insert(0) += 1;
                }
            }
            if let (Some(id), Some(baseline)) = (
                &snapshot.identity.remote_id,
                snapshot.baseline.remote.as_ref(),
            ) {
                if snapshot.baseline.state == crate::inventory::models::BaselineState::Synced
                    && snapshot.baseline.local.is_some()
                    && baseline.id.as_ref() == Some(id)
                    && matches!(&snapshot.identity.local_identity, Evidence::Known(_))
                {
                    inventory_associations.insert(id.clone());
                }
            }
        }
        let mut grouped: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for snapshot in snapshots {
            inventory_indexes.advance();
            if let Some(id) = &snapshot.identity.remote_id {
                grouped.entry(id).or_default().push(snapshot);
            }
        }
        inventory_indexes.finish();
        let mut associations = trace.batch(Work::Index, grouped.len());
        let mut associated = BTreeMap::from([(root.clone(), Path::new())]);
        let mut local_parents: BTreeMap<Path, Vec<RemoteId>> = BTreeMap::new();
        for (id, records) in grouped {
            associations.advance();
            if records.len() != 1 {
                continue;
            }
            let snapshot = records[0];
            let current = identity_key(&snapshot.identity.local_identity)
                .and_then(|key| incarnations.get(&key))
                .map(|entries| {
                    entries
                        .iter()
                        .filter(|entry| entry.identity == snapshot.identity.local_identity)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let Some(l) = current.first().filter(|_| current.len() == 1) else {
                continue;
            };
            let Some(path) = l.path.as_ref() else {
                continue;
            };
            let Some(r) = remote.get(id) else {
                continue;
            };
            if snapshot.baseline.state == crate::inventory::models::BaselineState::Synced
                && !snapshot.pending_operations.iter().any(|op| {
                    matches!(
                        op.state,
                        crate::inventory::models::OperationState::Pending
                            | crate::inventory::models::OperationState::Running
                            | crate::inventory::models::OperationState::AppliedUnconfirmed
                    )
                })
                && (snapshot.local_path.as_ref() == Some(path)
                    || matches!(&l.identity, Evidence::Known(i) if i.birth_ns.is_some()))
                && l.kind == Evidence::Known(FileKind::Directory)
                && matches!((&l.identity,&snapshot.identity.local_identity),(Evidence::Known(a),Evidence::Known(b)) if a == b)
                && r.state == FileState::Present
                && r.trashed == Evidence::Known(false)
                && matches!(&r.mime_type, Evidence::Known(mime) if crate::providers::kind(mime) == crate::providers::RemoteKind::Directory)
            {
                associated.insert(id.clone(), path.clone());
                local_parents
                    .entry(path.clone())
                    .or_default()
                    .push(id.clone());
            }
        }
        associations.finish();
        let by_remote: BTreeMap<_, _> = snapshots
            .iter()
            .filter_map(|snapshot| {
                snapshot
                    .identity
                    .remote_id
                    .as_ref()
                    .map(|id| (id, snapshot))
            })
            .collect();
        let names: BTreeMap<_, _> = remote
            .iter()
            .filter_map(|(id, entry)| {
                let snapshot = by_remote.get(id).copied();
                let deferred = snapshot.is_some_and(|s| {
                    s.baseline.projection
                        == Some(crate::inventory::models::ProjectionKind::RemoteOnlyShortcut)
                }) || (on_demand
                    && snapshot.is_none_or(|s| {
                        s.baseline.state != crate::inventory::models::BaselineState::Synced
                    }));
                match (&entry.name, &entry.mime_type) {
                    (Evidence::Known(name), Evidence::Known(mime)) => {
                        crate::placeholder::local_name(name, mime, deferred)
                            .map(|name| (id.clone(), name))
                    }
                    _ => None,
                }
            })
            .collect();
        let mut remote_indexes = trace.batch(Work::Index, remote.len());
        let mut matches: BTreeMap<_, Vec<_>> = BTreeMap::new();
        let mut siblings: BTreeMap<RemoteId, (Vec<String>, Vec<RemoteId>)> = BTreeMap::new();
        let projected = projected_paths(&remote, root, &names);
        let mut projected_matches: BTreeMap<_, Vec<_>> = BTreeMap::new();
        let mut candidates: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for (id, entry) in &remote {
            remote_indexes.advance();
            if entry.state == FileState::Present && entry.trashed == Evidence::Known(false) {
                if let (Evidence::Known(parents), Evidence::Known(name)) =
                    (&entry.parents, &entry.name)
                {
                    if parents.len() == 1 {
                        let (names, associations) = siblings.entry(parents[0].clone()).or_default();
                        names.push(name.clone());
                        if inventory_associations.contains(id) {
                            associations.push(id.clone());
                        }
                    }
                }
            }
            if entry.state != FileState::Present || entry.trashed != Evidence::Known(false) {
                continue;
            }
            if let (Evidence::Known(parents), Evidence::Known(name)) = (&entry.parents, &entry.name)
            {
                if parents.len() == 1 {
                    if let Evidence::Known(_) = &entry.mime_type {
                        if let Some(name) = names.get(id).cloned() {
                            projected_matches
                                .entry((parents[0].clone(), name))
                                .or_default()
                                .push(id.clone());
                        }
                    }
                    matches
                        .entry((parents[0].clone(), name.clone()))
                        .or_default()
                        .push(id.clone());
                }
            }
            if let Some(path) = projected.get(id) {
                candidates.entry(path.clone()).or_default().push(*entry);
            }
        }
        remote_indexes.finish();
        for (names, associations) in siblings.values_mut() {
            names.sort();
            names.dedup();
            associations.sort();
            associations.dedup();
        }
        Self {
            names,
            snapshots,
            captures,
            local,
            remote,
            siblings,
            local_names,
            associated,
            local_parents,
            matches,
            projected,
            candidates,
            projected_matches,
            local_identities,
            incarnations,
            owners,
            persisted_identities,
            local_complete,
            remote_complete,
        }
    }
}
fn same_evidence(previous: &ScopeCapture, incoming: &ScopeCapture, trace: Trace<'_>) -> bool {
    if previous.coverage != ObservationCoverage::Complete
        || incoming.coverage != ObservationCoverage::Complete
    {
        return false;
    }
    let equal_event = |a: &Option<crate::models::ObservationEvent>,
                       b: &Option<crate::models::ObservationEvent>| {
        match (a, b) {
            (Some(a), Some(b)) => {
                let mut a = a.clone();
                a.observed_at = b.observed_at;
                a == *b
            }
            (None, None) => true,
            _ => false,
        }
    };
    let total = match &incoming.entries {
        CaptureEntries::Local(entries) => entries.len(),
        CaptureEntries::Remote(entries) => entries.len(),
    };
    let mut comparison = trace.batch(Work::Compare, total);
    let equal = match (&previous.entries, &incoming.entries) {
        (CaptureEntries::Local(a), CaptureEntries::Local(b)) => {
            a.len() == b.len()
                && a.iter().zip(b).all(|(a, b)| {
                    comparison.advance();
                    a.previous_path == b.previous_path
                        && a.coverage == b.coverage
                        && local_state(a.clone()) == local_state(b.clone())
                        && equal_event(&a.event, &b.event)
                })
        }
        (CaptureEntries::Remote(a), CaptureEntries::Remote(b)) => {
            a.len() == b.len()
                && a.iter().zip(b).all(|(a, b)| {
                    comparison.advance();
                    a.coverage == b.coverage
                        && remote_state(a.clone()) == remote_state(b.clone())
                        && equal_event(&a.event, &b.event)
                })
        }
        _ => false,
    };
    comparison.finish();
    equal
}

impl Captures {
    fn republish(&self, mut files: Vec<File>, trace: Trace<'_>) -> Vec<File> {
        let locals = self.locals(trace);
        let remotes = self.remotes(trace);
        let mut reuse = trace.batch(Work::Reuse, files.len());
        let local = self.local.as_ref().unwrap();
        let remote = self.remote.as_ref().unwrap();
        for file in &mut files {
            let observations = &mut file.observations;
            observations.local_generation = Some(local.generation);
            observations.remote_generation = Some(remote.generation);
            observations.local_epoch = Some(local.collect_epoch);
            observations.remote_epoch = Some(remote.collect_epoch);
            observations.observed_at = local.observed_at;
            for event in &mut observations.events {
                let current = if let Some(id) = &event.remote_id {
                    remotes.get(id).and_then(|entry| entry.event.as_ref())
                } else {
                    event
                        .new_path
                        .as_ref()
                        .or(event.old_path.as_ref())
                        .and_then(|path| locals.get(path))
                        .and_then(|entry| entry.event.as_ref())
                };
                if let Some(current) = current {
                    *event = current.clone();
                }
            }
            if observations.latest_origin == ObservationOrigin::Remote {
                if let Some(entry) = file.remote.id.as_ref().and_then(|id| remotes.get(id)) {
                    observations.remote_page_token = entry.page_token.clone();
                }
            }
            reuse.advance();
        }
        reuse.finish();
        files
    }

    pub(super) fn locals(&self, trace: Trace<'_>) -> BTreeMap<Path, &LocalObservation> {
        match self.local.as_ref().map(|c| &c.entries) {
            Some(CaptureEntries::Local(entries)) => {
                let mut batch = trace.batch(Work::Index, entries.len());
                let index = entries
                    .iter()
                    .inspect(|_| batch.advance())
                    .filter_map(|e| e.path.clone().map(|p| (p, e)))
                    .collect();
                batch.finish();
                index
            }
            _ => BTreeMap::new(),
        }
    }
    pub(super) fn remotes(&self, trace: Trace<'_>) -> BTreeMap<RemoteId, &RemoteObservation> {
        match self.remote.as_ref().map(|c| &c.entries) {
            Some(CaptureEntries::Remote(entries)) => {
                let mut batch = trace.batch(Work::Index, entries.len());
                let index = entries
                    .iter()
                    .inspect(|_| batch.advance())
                    .filter_map(|e| e.remote_id.clone().map(|id| (id, e)))
                    .collect();
                batch.finish();
                index
            }
            _ => BTreeMap::new(),
        }
    }
    fn observations(&self, trace: Trace<'_>) -> Vec<Observation> {
        let mut result = Vec::new();
        if let Some(ScopeCapture {
            entries: CaptureEntries::Local(entries),
            ..
        }) = &self.local
        {
            let mut batch = trace.batch(Work::Build, entries.len());
            result.extend(
                entries
                    .iter()
                    .cloned()
                    .inspect(|_| batch.advance())
                    .map(|data| Observation::Local {
                        source: if data
                            .event
                            .as_ref()
                            .is_some_and(|e| e.origin == ObservationOrigin::Local)
                        {
                            LocalObservationSource::Watcher
                        } else {
                            LocalObservationSource::Scanner
                        },
                        data,
                    }),
            );
            batch.finish();
        }
        if let Some(ScopeCapture {
            entries: CaptureEntries::Remote(entries),
            ..
        }) = &self.remote
        {
            let mut batch = trace.batch(Work::Build, entries.len());
            result.extend(
                entries
                    .iter()
                    .cloned()
                    .inspect(|_| batch.advance())
                    .map(Observation::Remote),
            );
            batch.finish();
        }
        result
    }
}
fn valid_name(name: &str) -> bool {
    crate::projections::valid_name(name)
}

/// Projects a captured forest with an iterative, memoized depth-first traversal.
///
/// Each identity has one parent and must reach the configured root through present
/// directories. A gray entry is recorded as `None` before visiting its parent;
/// encountering it again rejects a cycle and every dependent projection. Missing
/// parents and unsupported names also remain unprojectable, never absent.
///
/// Tree invariants follow Kleppmann et al., *A Highly-Available Move Operation for
/// Replicated Trees* (2022), <https://martin.kleppmann.com/papers/move-op.pdf>.
/// This is validation of observed state, not their operation-log CRDT. Every edge
/// is visited once; ordered indexes cost O((V+E) log V), plus the size of emitted
/// paths. The explicit stack uses O(V) space and has no arbitrary depth cutoff.
pub(super) fn projected_paths(
    entries: &BTreeMap<RemoteId, &RemoteObservation>,
    root: &RemoteId,
    names: &BTreeMap<RemoteId, String>,
) -> BTreeMap<RemoteId, Path> {
    let mut memo: BTreeMap<RemoteId, Option<Path>> = BTreeMap::new();
    for start in entries.keys() {
        let mut stack = Vec::new();
        let mut current = start.clone();
        let mut path = loop {
            if &current == root {
                break Some(Path::new());
            }
            if let Some(path) = memo.get(&current) {
                break path.clone();
            }
            memo.insert(current.clone(), None);
            let Some(entry) = entries.get(&current) else {
                break None;
            };
            let (Evidence::Known(name), Evidence::Known(parents)) = (&entry.name, &entry.parents)
            else {
                break None;
            };
            if entry.state != FileState::Present
                || entry.trashed != Evidence::Known(false)
                || !valid_name(name)
                || !names.contains_key(&current)
                || parents.len() != 1
            {
                break None;
            }
            if &parents[0] != root
                && !entries.get(&parents[0]).is_some_and(|parent| {
                    parent.state == FileState::Present
                        && matches!(&parent.mime_type, Evidence::Known(mime)
                    if crate::providers::kind(mime) == crate::providers::RemoteKind::Directory)
                })
            {
                break None;
            }
            stack.push(current);
            current = parents[0].clone();
        };
        while let Some(id) = stack.pop() {
            path = path.map(|parent| parent.join(&names[&id]));
            memo.insert(id, path.clone());
        }
    }
    memo.into_iter()
        .filter_map(|(id, path)| path.map(|path| (id, path)))
        .collect()
}
