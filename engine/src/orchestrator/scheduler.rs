//! Disposable plans and scoped asynchronous execution continuations.
use super::*;
use operations::models::{Operation, OperationResult};

pub(super) struct ExecutionPlan {
    pub(super) file: File,
    pub(super) item: SynchronizationItem,
    pub(super) correlation: Option<CorrelationReference>,
    pub(super) outcome: ProcessingOutcome,
    pub(super) total: u64,
    pub(super) dispatched: u64,
    pub(super) completed: Vec<u64>,
    pub(super) downloads_new_replica: bool,
    pub(super) uploads_new_replica: bool,
    pub(super) registered_remote: bool,
    pub(super) registered_local: bool,
    pub(super) remaining: std::vec::IntoIter<Operation>,
    pub(super) input: File,
    pub(super) resources: Resources,
    pub(super) halted: bool,
}
pub(super) struct InFlight {
    plan: ExecutionPlan,
    pub(super) request: ExecuteOperationRequest,
    pub(super) guard: observations::Guard,
    pub(super) context: ActivityContext,
    execution: consolidation::Span,
    public_operation: SynchronizationOperation,
    internal_registration: bool,
    registers_remote_download: bool,
    registers_local_upload: bool,
}
impl Orchestrator {
    pub(super) async fn next_step(
        &mut self,
        plan: ExecutionPlan,
    ) -> Result<InFlight, Box<ExecutionPlan>> {
        let ExecutionPlan {
            mut file,
            item,
            correlation,
            outcome,
            total,
            mut dispatched,
            completed,
            downloads_new_replica,
            uploads_new_replica,
            registered_remote,
            registered_local,
            mut remaining,
            input,
            resources,
            halted,
        } = plan;
        macro_rules! pack {
            () => {
                ExecutionPlan {
                    file,
                    item,
                    correlation,
                    outcome,
                    total,
                    dispatched,
                    completed,
                    downloads_new_replica,
                    uploads_new_replica,
                    registered_remote,
                    registered_local,
                    remaining,
                    input,
                    resources,
                    halted,
                }
            };
        }
        if halted {
            return Err(Box::new(pack!()));
        }
        let Some(mut operation) = remaining.next() else {
            return Err(Box::new(pack!()));
        };
        if file.environment.on_demand != self.on_demand.load(std::sync::atomic::Ordering::Acquire) {
            self.block(
                item.clone(),
                issue(
                    SynchronizationIssueKind::DeferredFor(SynchronizationWait::FreshObservations),
                    true,
                ),
            );
            return Err(Box::new(pack!()));
        }
        if *self.stop.borrow() {
            return Err(Box::new(pack!()));
        }
        if operation
            .depends_on
            .iter()
            .any(|step| !completed.contains(step))
        {
            self.block(
                item.clone(),
                issue(SynchronizationIssueKind::InvalidInput, false),
            );
            return Err(Box::new(pack!()));
        }
        let execution_id = match execution_id() {
            Ok(id) => id,
            Err(()) => {
                self.block(
                    item.clone(),
                    issue(SynchronizationIssueKind::WorkerFailed, false),
                );
                return Err(Box::new(pack!()));
            }
        };
        if operation.action == OperationAction::Adopt {
            let selected: Vec<_> = file
                .association_candidates
                .iter()
                .filter(|candidate| {
                    candidate.local.path == operation.local_path
                        && candidate.remote.id == operation.remote_id
                })
                .collect();
            if selected.len() == 1 {
                file.local = selected[0].local.clone();
                file.remote = selected[0].remote.clone();
                file.identity.remote_id = file.remote.id.clone();
                file.identity.local_identity = file.local.identity.clone();
            }
        }
        if file.identity.item_id.is_none()
            && matches!(
                operation.action,
                OperationAction::RegisterIdentity | OperationAction::Adopt
            )
            && file.registration_id.as_ref() == Some(&operation.item_ref)
        {
            file.identity.item_id = Some(operation.item_ref.clone());
            file.inventory_revision = Some(0);
        }
        // Refresh command preconditions only from verified receipts of earlier steps.
        operation.local_path = file.local.path.clone();
        if matches!(
            operation.action,
            OperationAction::UpdateRemoteContent | OperationAction::UpdateLocalContent
        ) {
            if let Evidence::Known(name) = &file.local.name {
                operation.name = Some(name.clone());
            }
        }
        operation.remote_id = file.identity.remote_id.clone();
        if let Some(preconditions) = &mut operation.preconditions {
            preconditions.observed_remote_version = match file.remote.version {
                Evidence::Known(version) => Some(version),
                _ => None,
            };
        }
        let registers_remote_download = downloads_new_replica
            && operation.action == OperationAction::RegisterIdentity
            && file.identity.remote_id.is_some();
        let registers_local_upload = uploads_new_replica
            && operation.action == OperationAction::RegisterIdentity
            && file.identity.remote_id.is_none()
            && matches!(file.local.identity, Evidence::Known(_));
        let internal_registration = registers_remote_download || registers_local_upload;
        let rename = match operation.action {
            OperationAction::RenameRemote => {
                Some((SynchronizationRenameOrigin::Local, &file.remote.name))
            }
            OperationAction::RenameLocal => {
                Some((SynchronizationRenameOrigin::Remote, &file.local.name))
            }
            _ => None,
        }
        .and_then(|(origin, previous)| match (previous, &operation.name) {
            (Evidence::Known(previous_name), Some(new_name)) => Some(SynchronizationRename {
                origin,
                previous_name: previous_name.clone(),
                new_name: new_name.clone(),
            }),
            _ => None,
        });
        let movement =
            match (operation.action, &file.local.parent) {
                (OperationAction::MoveRemote, Evidence::Known(destination)) => {
                    match &file.environment.destination_local_parent {
                        Evidence::Known(source) => Some(SynchronizationMove {
                            origin: SynchronizationMoveOrigin::Local,
                            source_parent: source.clone(),
                            destination_parent: destination.clone(),
                        }),
                        _ => None,
                    }
                }
                (OperationAction::MoveLocal, Evidence::Known(source)) => operation
                    .parent
                    .as_ref()
                    .map(|destination| SynchronizationMove {
                        origin: SynchronizationMoveOrigin::Remote,
                        source_parent: source.clone(),
                        destination_parent: destination.clone(),
                    }),
                _ => None,
            };
        let workspace_shortcut = match operation.action {
            OperationAction::CreateLocalShortcut => Some(WorkspaceShortcutActivity::Create),
            OperationAction::RenameLocal
            | OperationAction::MoveLocal
            | OperationAction::ConfirmBaseline
                if file.baseline.projection
                    == Some(crate::inventory::models::ProjectionKind::GoogleWorkspaceShortcut) =>
            {
                Some(WorkspaceShortcutActivity::Update)
            }
            _ => None,
        };
        let public_operation = SynchronizationOperation {
            workspace_shortcut,
            movement,
            trash: match operation.action {
                OperationAction::RemoveLocal => Some(SynchronizationTrashDestination::Local),
                OperationAction::TrashRemote => Some(SynchronizationTrashDestination::Remote),
                _ => None,
            },
            directory_creation: match operation.action {
                OperationAction::CreateLocalDirectory => {
                    Some(SynchronizationDirectoryDestination::Local)
                }
                OperationAction::CreateRemoteDirectory => {
                    Some(SynchronizationDirectoryDestination::Remote)
                }
                _ => None,
            },
            rename,
            id: execution_id.0.clone(),
            newly_observed_remote: registered_remote
                && operation.action == OperationAction::Download,
            newly_observed_local: registered_local && operation.action == OperationAction::Upload,
            updates_local_content: operation.action == OperationAction::UpdateLocalContent,
            updates_remote_content: operation.action == OperationAction::UpdateRemoteContent,
            item_id: operation.item_ref.clone(),
            display_name: operation.name.clone().or_else(|| match &file.remote.name {
                Evidence::Known(name) => Some(name.clone()),
                _ => None,
            }),
        };
        if !internal_registration {
            self.publish_execution(
                if workspace_shortcut.is_some() {
                    SynchronizationActivity::ProjectingWorkspace
                } else {
                    activity(operation.action)
                },
                &SynchronizationItem {
                    item_id: file.identity.item_id.clone(),
                    remote_id: file.identity.remote_id.clone(),
                    local_path: file.local.path.clone(),
                    display_name: public_operation.display_name.clone(),
                },
                &public_operation,
                completed.len() as u64,
                total,
            );
        }
        let execution = self.coordinator.begin_with_dispatch(
            Phase::Execution,
            correlation.clone(),
            Some(consolidation::Dispatch {
                id: execution_id.clone(),
                action: operation.action,
                item: item.clone(),
                kind: match file.local.kind {
                    Evidence::Known(kind) => Some(kind),
                    _ => None,
                },
                outcome: None,
                failure: None,
            }),
        );
        dispatched += 1;
        self.operation_counts.dispatched += 1;
        self.coordinator.update(
            self,
            Some(Plan {
                item: item.clone(),
                total: total as usize,
                confirmed: completed.len(),
                executing_step: operation.step,
                awaiting_execution: remaining.len(),
                awaiting_dependency: remaining
                    .as_slice()
                    .iter()
                    .filter(|op| {
                        op.depends_on
                            .iter()
                            .any(|dependency| !completed.contains(dependency))
                    })
                    .count(),
                remaining_steps: remaining
                    .as_slice()
                    .iter()
                    .take(consolidation::DETAIL_LIMIT)
                    .map(|op| {
                        (
                            op.step,
                            op.depends_on
                                .iter()
                                .take(consolidation::DETAIL_LIMIT)
                                .copied()
                                .collect(),
                        )
                    })
                    .collect(),
            }),
        );
        if !self.coordinator.publish_boundary().await {
            return Err(Box::new(pack!()));
        }

        let context = ActivityContext {
            parent: Some(execution.identity.clone()),
            correlation: correlation.clone(),
        };
        let guard = self.observations.guard(&file);
        let request = ExecuteOperationRequest {
            operation,
            execution_id,
            expected_revision: file.inventory_revision,
            identity: file.identity.clone(),
            local: file.local.clone(),
            remote: file.remote.clone(),
            completed_steps: completed.clone(),
        };
        Ok(InFlight {
            plan: pack!(),
            request,
            guard,
            context,
            execution,
            public_operation,
            internal_registration,
            registers_remote_download,
            registers_local_upload,
        })
    }

    pub(super) fn complete_step(
        &mut self,
        flight: InFlight,
        result: OperationResult,
    ) -> ExecutionPlan {
        let InFlight {
            plan,
            request,
            execution,
            public_operation,
            internal_registration,
            registers_remote_download,
            registers_local_upload,
            ..
        } = flight;
        let ExecutionPlan {
            mut file,
            item,
            correlation,
            mut outcome,
            total,
            dispatched,
            mut completed,
            downloads_new_replica,
            uploads_new_replica,
            mut registered_remote,
            mut registered_local,
            remaining,
            input,
            resources,
            halted: _,
        } = plan;
        let step = request.operation.step;
        let expected_id = request.execution_id;
        let expected_item = request.operation.item_ref;
        let expected_action = request.operation.action;
        let source_path = file.local.path.clone();
        let confirmed = result.operation_id == expected_id
            && result.item_id == expected_item
            && result.action == expected_action
            && result.status == OperationResultStatus::Succeeded
            && result.effect.as_ref().is_some_and(|effect| effect.verified)
            && result.inventory_write.as_ref().is_some_and(|write| {
                write.status == WriteStatus::Written
                    && write
                        .revision
                        .is_some_and(|revision| revision > file.inventory_revision.unwrap_or(0))
            });
        execution.finish_dispatch(confirmed, result.status, result.error.clone());
        if confirmed {
            self.retries.resolved(&item);
            self.operation_counts.confirmed += 1;
            if let Some(effect) = &result.effect {
                if let Some(local) = &effect.local {
                    file.local = local.clone();
                    file.identity.local_identity = local.identity.clone();
                }
                if let Some(remote) = &effect.remote {
                    file.remote = remote.clone();
                }
                if effect.remote_id.is_some() {
                    file.identity.remote_id = effect.remote_id.clone();
                }
            }
            file.inventory_revision = result
                .inventory_write
                .as_ref()
                .and_then(|write| write.revision);
            registered_remote |= registers_remote_download;
            registered_local |= registers_local_upload;
            completed.push(step);
            let identity_only_confirmation = expected_action == OperationAction::ConfirmBaseline
                && file.environment.local_replacement == Evidence::Known(true)
                && file.baseline.local.as_ref().is_some_and(|old| {
                    old.path == file.local.path
                        && old.name == file.local.name
                        && old.parent == file.local.parent
                        && old.kind == file.local.kind
                        && old.size == file.local.size
                        && old.checksum == file.local.checksum
                })
                && file
                    .baseline
                    .remote
                    .as_ref()
                    .is_some_and(|old| crate::conflicts::remote_matches(old, &file.remote));
            if identity_only_confirmation {
                // Confirmation changes Inventory, not either replica. Rebuild Context
                // from the current captures without invalidating independent plans or
                // probing every remote item after each refreshed Portal identity.
                self.invalidate_transient(&resources);
                self.local_refresh.notify_one();
            } else if expected_action != OperationAction::RegisterIdentity {
                self.invalidate_transient(&resources);
                let epoch = self
                    .capture_epoch
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
                    + 1;
                if file.observations.local_epoch.is_some()
                    && file.observations.remote_epoch.is_some()
                {
                    let scoped = matches!(
                        expected_action,
                        OperationAction::Download
                            | OperationAction::Upload
                            | OperationAction::UpdateLocalContent
                            | OperationAction::UpdateRemoteContent
                            | OperationAction::CreateLocalDirectory
                            | OperationAction::CreateRemoteDirectory
                            | OperationAction::CreateLocalShortcut
                            | OperationAction::CreatePlaceholder
                            | OperationAction::Materialize
                    )
                    .then(|| result.effect.as_ref())
                    .flatten()
                    .and_then(|effect| {
                        refresh::Dependencies::for_effect(expected_item, effect).map(
                            |dependencies| {
                                if matches!(expected_action, OperationAction::Materialize) {
                                    dependencies.include_source_path(source_path.clone())
                                } else {
                                    dependencies
                                }
                            },
                        )
                    });
                    if let Some(dependencies) = scoped {
                        self.affected.record(epoch, dependencies);
                    } else {
                        self.wait_for_refresh(epoch);
                    }
                }
                let _refresh = self.coordinator.begin(Phase::Refresh, correlation.clone());
                self.local_refresh.notify_one();
                self.remote_refresh.notify_one();
            }
        } else {
            self.invalidate_queued(&resources);
            self.operation_counts.unconfirmed += 1;
            let kind = match result.status {
                OperationResultStatus::Unconfirmed => SynchronizationIssueKind::RecoveryRequired,
                OperationResultStatus::Skipped => SynchronizationIssueKind::PreconditionFailed,
                OperationResultStatus::Succeeded => SynchronizationIssueKind::RecoveryRequired,
                OperationResultStatus::Failed => SynchronizationIssueKind::OperationFailed,
            };
            let epoch = self
                .capture_epoch
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
                + 1;
            if file.observations.local_epoch.is_some() && file.observations.remote_epoch.is_some() {
                self.wait_for_refresh(epoch);
            }
            self.local_refresh.notify_one();
            self.remote_refresh.notify_one();
            // Only a proven non-applied cancellation is an ordinary refresh wait.
            // A staged or otherwise uncertain effect still requires recovery attention.
            let invalidated = result.status == OperationResultStatus::Failed
                && result
                    .error
                    .as_ref()
                    .is_some_and(|error| error.code == "ObservationInvalidated");
            let kind = if invalidated {
                SynchronizationIssueKind::DeferredFor(SynchronizationWait::FreshObservations)
            } else if public_operation.trash.is_some() {
                match kind {
                    SynchronizationIssueKind::RecoveryRequired => {
                        SynchronizationIssueKind::TrashRecoveryRequired
                    }
                    _ => SynchronizationIssueKind::TrashRefused,
                }
            } else {
                kind
            };
            if invalidated {
                self.retries.resolved(&item);
            }
            if !invalidated
                && matches!(
                    result.status,
                    OperationResultStatus::Failed | OperationResultStatus::Skipped
                )
            {
                self.retries.failed(
                    &item,
                    &file,
                    result.error.as_ref().is_some_and(|error| error.retryable),
                    std::time::Instant::now(),
                );
            }
            self.block(
                item.clone(),
                issue(
                    kind,
                    !matches!(
                        kind,
                        SynchronizationIssueKind::RecoveryRequired
                            | SynchronizationIssueKind::TrashRecoveryRequired
                    ) && result.error.as_ref().is_some_and(|error| error.retryable),
                ),
            );
        }
        outcome.results.push(result);
        if confirmed && !internal_registration {
            self.publish_execution(
                SynchronizationActivity::Applying,
                &SynchronizationItem {
                    item_id: file.identity.item_id.clone(),
                    remote_id: file.identity.remote_id.clone(),
                    local_path: file.local.path.clone(),
                    display_name: public_operation.display_name.clone(),
                },
                &public_operation,
                completed.len() as u64,
                total,
            );
        }

        ExecutionPlan {
            file,
            item,
            correlation,
            outcome,
            total,
            dispatched,
            completed,
            downloads_new_replica,
            uploads_new_replica,
            registered_remote,
            registered_local,
            remaining,
            input,
            resources,
            halted: !confirmed,
        }
    }

    /// Confirmed writes invalidate disposable work in their read/write footprint.
    /// Persistent conflicts and uncertain effects survive and are recovered normally.
    /// This is semantic work invalidation, not a special rename or pathname retry.
    fn invalidate_transient(&mut self, resources: &Resources) {
        self.invalidate_queued(resources);
        let stale: Vec<_> = self
            .pending
            .iter()
            .filter(|(_, pending)| {
                pending::transient(pending.issue.kind) && resources.affects(&pending.item)
            })
            .map(|(key, _)| key.clone())
            .collect();
        for key in stale {
            self.pending.remove(&key);
            self.blockers.remove(&key);
            self.retries.resolved(&key);
        }
    }

    /// An execution receipt supersedes conflicting unstarted plans. This never
    /// clears durable recovery evidence or alters plans that already dispatched.
    fn invalidate_queued(&mut self, resources: &Resources) {
        // A queued plan has not acquired a durable effect yet. A completed
        // conflicting execution supersedes its inputs even before detectors publish
        // the next capture. Continuing plans keep their verified receipts/reservations.
        for plan in &mut self.queued {
            if plan.dispatched == 0 && resources.conflicts(&plan.resources) {
                plan.halted = true;
                plan.outcome.decision = DecisionStatus::Defer;
            }
        }
    }

    pub(super) fn finish_plan(&mut self, plan: ExecutionPlan) -> ProcessingOutcome {
        self.active_items.remove(&plan.item);
        self.operation_counts.abandoned_before_dispatch += plan.total - plan.dispatched;
        self.initial_sync.assessed(
            &plan.input,
            &plan.outcome,
            self.capture_epoch.load(std::sync::atomic::Ordering::SeqCst),
            &self.blockers,
        );
        if !*self.stop.borrow() {
            self.settle();
        } else {
            self.coordinator.update(self, None);
        }
        plan.outcome
    }
}

/// Atomic resource-set reservation, inspired by Gray et al. (1975),
/// <https://infolab.usc.edu/csci599/Fall2008/papers/a-3.pdf>.
///
/// The sole coordinator reserves a whole plan or nothing, so internal deadlock
/// cannot arise. Item/location writes exclude ancestors' subtree effects while
/// independent siblings share ancestor reads. Unknown ancestry serializes the
/// scope. External writers remain subject to Operations' OCC checks and journal.
/// Checking two plans costs O(P*Q + R*log R), where P/Q are retained path counts
/// and R is the number of remote resources; no filesystem tree is copied here.
#[derive(Clone)]
pub(super) struct Resources {
    paths: BTreeSet<crate::models::Path>,
    writes: BTreeSet<crate::models::RemoteId>,
    reads: BTreeSet<crate::models::RemoteId>,
    namespaces: BTreeSet<(crate::models::RemoteId, String)>,
    scope: bool,
}
impl Resources {
    pub(super) fn for_plan(
        file: &File,
        operations: &[Operation],
        observations: &observations::Observations,
    ) -> Self {
        let mut paths: BTreeSet<_> = file.local.path.iter().cloned().collect();
        paths.extend(file.baseline.local.iter().filter_map(|l| l.path.clone()));
        let mut writes: BTreeSet<_> = file.identity.remote_id.iter().cloned().collect();
        let mut parents = BTreeSet::new();
        if let Evidence::Known(ids) = &file.remote.parents {
            parents.extend(ids.iter().cloned());
        }
        let mut namespaces = BTreeSet::new();
        for op in operations {
            writes.extend(op.remote_id.iter().cloned());
            parents.extend(op.parent_id.iter().cloned());
            paths.extend(op.local_path.iter().cloned());
            if let (Some(path), Some(name)) = (&file.local.path, &op.name) {
                paths.insert(path.with_file_name(name));
            }
            if let (Some(parent), Some(name)) = (&op.parent, &op.name) {
                paths.insert(parent.join(name));
            }
            if op.action == OperationAction::Materialize {
                if let Some(path) = &op.local_path {
                    if let Ok(target) = crate::placeholder::content_path(path) {
                        paths.insert(target);
                    }
                }
            }
            if let Some(name) = &op.name {
                namespaces.extend(op.parent_id.iter().map(|p| (p.clone(), name.clone())));
            }
        }
        // Rename commands may omit parent_id because the provider keeps the
        // existing parent. Reserve that namespace too, including representation
        // names that differ from local placeholder filenames.
        for parent in &parents {
            for operation in operations {
                if let Some(name) = &operation.name {
                    namespaces.insert((parent.clone(), name.clone()));
                }
            }
        }
        let ancestry = observations.ancestors(
            &parents.into_iter().collect::<Vec<_>>(),
            &file.environment.remote_root_id,
        );
        Self {
            paths,
            writes,
            reads: ancestry.clone().unwrap_or_default(),
            namespaces,
            scope: ancestry.is_none(),
        }
    }
    fn affects(&self, item: &SynchronizationItem) -> bool {
        self.scope
            || item
                .remote_id
                .as_ref()
                .is_some_and(|id| self.writes.contains(id))
            || item.local_path.as_ref().is_some_and(|path| {
                self.paths
                    .iter()
                    .any(|changed| path.starts_with(changed) || changed.starts_with(path))
            })
    }
    pub(super) fn conflicts(&self, other: &Self) -> bool {
        self.scope
            || other.scope
            || self.paths.iter().any(|a| {
                other
                    .paths
                    .iter()
                    .any(|b| a.starts_with(b) || b.starts_with(a))
            })
            || self
                .writes
                .iter()
                .any(|id| other.writes.contains(id) || other.reads.contains(id))
            || other.writes.iter().any(|id| self.reads.contains(id))
            || self
                .namespaces
                .iter()
                .any(|slot| other.namespaces.contains(slot))
    }
}

/// Kahn's finite-plan algorithm (1962), <https://doi.org/10.1145/368996.369025>.
///
/// Reject duplicate identities, missing dependencies and cycles before any intent
/// becomes durable. A ready queue and adjacency lists visit each node/edge once
/// (expected O(V+E) with hash indexes, O(V+E) auxiliary space). Stable input order
/// breaks ties only for reproducibility; independent nodes need no ordering edge.
/// Renumbering preserves the executor's strictly preceding dependency contract.
pub(super) fn order_operations(operations: Vec<Operation>) -> Option<Vec<Operation>> {
    use std::collections::{HashMap, VecDeque};
    let mut index = HashMap::new();
    for (i, op) in operations.iter().enumerate() {
        if op.step == 0 || index.insert(op.step, i).is_some() {
            return None;
        }
    }
    let mut edges = vec![Vec::new(); operations.len()];
    let mut indegree = vec![0; operations.len()];
    for (i, op) in operations.iter().enumerate() {
        for dependency in &op.depends_on {
            let predecessor = *index.get(dependency)?;
            edges[predecessor].push(i);
            indegree[i] += 1;
        }
    }
    let mut ready: VecDeque<_> = indegree
        .iter()
        .enumerate()
        .filter_map(|(i, n)| (*n == 0).then_some(i))
        .collect();
    let mut order = Vec::new();
    while let Some(i) = ready.pop_front() {
        order.push(i);
        for &successor in &edges[i] {
            indegree[successor] -= 1;
            if indegree[successor] == 0 {
                ready.push_back(successor);
            }
        }
    }
    if order.len() != operations.len() {
        return None;
    }
    let new_steps: HashMap<_, _> = order
        .iter()
        .enumerate()
        .map(|(position, &i)| (operations[i].step, position as u64 + 1))
        .collect();
    let mut operations: Vec<_> = operations.into_iter().map(Some).collect();
    Some(
        order
            .into_iter()
            .map(|i| {
                let mut op = operations[i].take().unwrap();
                op.step = new_steps[&op.step];
                for dependency in &mut op.depends_on {
                    *dependency = new_steps[dependency];
                }
                op
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    /// The oracle enumerates all linear orders, independently of Kahn's degree
    /// counts. All directed graphs on three nodes include self-loops, reciprocal
    /// cycles, disconnected components and multiple valid schedules.
    #[test]
    fn every_small_dependency_graph_matches_independent_permutation_oracle() {
        let file = analyzer::tests::initial_local(false, false);
        let template = analyzer::analyze(&file).operations.remove(0);
        let permutations = [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ];
        for graph in 0..512 {
            let edge = |from: usize, to: usize| graph & (1 << (from * 3 + to)) != 0;
            let feasible = permutations.iter().any(|order| {
                let mut position = [0; 3];
                for (i, node) in order.iter().enumerate() {
                    position[*node] = i;
                }
                (0..3).all(|a| (0..3).all(|b| !edge(a, b) || position[a] < position[b]))
            });
            let operations = (0..3)
                .map(|node| {
                    let mut op = template.clone();
                    op.step = node as u64 + 1;
                    op.depends_on = (0..3)
                        .filter(|&predecessor| edge(predecessor, node))
                        .map(|n| n as u64 + 1)
                        .collect();
                    op
                })
                .collect();
            let result = order_operations(operations);
            assert_eq!(result.is_some(), feasible, "graph={graph}");
            if let Some(ordered) = result {
                assert!(ordered
                    .iter()
                    .all(|op| op.depends_on.iter().all(|&d| d < op.step)));
            }
        }
    }
    #[test]
    fn finite_plans_reject_cycles_and_missing_or_duplicate_nodes() {
        let file = analyzer::tests::initial_local(false, false);
        let plan = analyzer::analyze(&file).operations;
        let mut reversed = plan.clone();
        reversed.reverse();
        assert_eq!(order_operations(reversed), Some(plan.clone()));
        let mut cycle = plan.clone();
        cycle[0].depends_on = vec![2];
        assert!(order_operations(cycle).is_none());
        let mut missing = plan.clone();
        missing[1].depends_on = vec![99];
        assert!(order_operations(missing).is_none());
        let mut duplicate = plan;
        duplicate[1].step = 1;
        assert!(order_operations(duplicate).is_none());
    }
    #[test]
    fn namespace_and_ancestor_reservations_exclude_only_related_work() {
        let file = analyzer::tests::initial_local(false, false);
        let mut rename = analyzer::analyze(&file).operations.pop().unwrap();
        rename.action = OperationAction::RenameRemote;
        rename.parent_id = None;
        let resources = Resources::for_plan(
            &file,
            std::slice::from_ref(&rename),
            &observations::Observations::default(),
        );
        let Evidence::Known(parents) = &file.remote.parents else {
            unreachable!()
        };
        assert!(resources
            .namespaces
            .contains(&(parents[0].clone(), rename.name.unwrap())));
        let resource = |path: &str| Resources {
            paths: BTreeSet::from([path.into()]),
            writes: BTreeSet::new(),
            reads: BTreeSet::new(),
            namespaces: BTreeSet::new(),
            scope: false,
        };
        let child = resource("a/child");
        assert!(child.conflicts(&resource("a")));
        assert!(resource("a").conflicts(&child));
        assert!(!child.conflicts(&resource("a/sibling")));
        let mut parent = resource("b");
        parent
            .writes
            .insert(crate::models::RemoteId("parent".into()));
        let mut descendant = resource("different-local-path");
        descendant
            .reads
            .insert(crate::models::RemoteId("parent".into()));
        assert!(parent.conflicts(&descendant));
        assert!(descendant.conflicts(&parent));
        descendant.reads.clear();
        parent
            .namespaces
            .insert((crate::models::RemoteId("p".into()), "n".into()));
        descendant.namespaces = parent.namespaces.clone();
        assert!(parent.conflicts(&descendant));
    }
}
