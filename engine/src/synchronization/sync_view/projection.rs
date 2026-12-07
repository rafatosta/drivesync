//! Resolve explicit hierarchy within one immutable root. Correlations never join action trees.
use super::{semantics::*, *};
use crate::{
    activity::{ActivityModule, ActivityReference},
    detectors::activity as d,
    inventory::activity as i,
    models::{FileKind, ItemId},
    orchestrator::{consolidation as c, operation_activity as o, DispatchStatus},
    SynchronizationItem, SynchronizationWait,
};
use std::{collections::BTreeMap, sync::Arc, time::Instant};

struct Node {
    started: Instant,
    parent: Option<ActivityKey>,
    related: Option<ActivityKey>,
    purpose: ActionKind,
    direction: Option<Direction>,
    item_kind: Option<FileKind>,
    analysis_origin: Option<crate::models::ObservationOrigin>,
    step: Step,
}
type Nodes = BTreeMap<ActivityKey, Node>;

struct Input<'a>(&'a c::RootSnapshot);
impl Input<'_> {
    fn key(&self, module: ActivityModule, producer: u64, generation: u64, id: u64) -> ActivityKey {
        let namespace = match module {
            ActivityModule::Orchestrator => Namespace::Coordination,
            ActivityModule::Operations => Namespace::Operation,
            ActivityModule::Inventory => Namespace::Storage,
            ActivityModule::Detectors => Namespace::Observation,
            ActivityModule::Analyzer => Namespace::Analysis,
        };
        ActivityKey {
            session: self.0.session,
            namespace,
            producer,
            generation,
            serial: id,
        }
    }
    fn reference(&self, r: &ActivityReference) -> Option<ActivityKey> {
        (r.account == self.0.scope.account && r.root.as_ref() == Some(&self.0.scope.root))
            .then(|| self.key(r.module, r.producer, r.session, r.id.0))
    }
    fn node(&self, id: ActivityKey, purpose: ActionKind, kind: StepKind, started: Instant) -> Node {
        Node {
            started,
            parent: None,
            related: None,
            purpose,
            direction: None,
            item_kind: None,
            analysis_origin: None,
            step: Step {
                id: StepId {
                    activity: id,
                    transition: 0,
                },
                bytes_per_second: None,
                kind,
                state: ActivityState::Running,
                progress: Progress::empty(Coverage::Indeterminate),
                item: None,
                started,
                updated: started,
            },
        }
    }
    fn coordination(&self, record: &c::Coordination) -> Node {
        use c::Phase::*;
        let (purpose, stage) = match record.phase {
            Preparing => (ActionKind::Prepare, StepKind::Prepare),
            Ownership => (ActionKind::Prepare, StepKind::AwaitResource),
            Recovery => (ActionKind::Recover, StepKind::CheckPriorEffect),
            Admission => (ActionKind::Analyze, StepKind::CheckPreconditions),
            AnalysisDispatch => (ActionKind::Analyze, StepKind::Analyze),
            Execution => (
                record
                    .dispatch
                    .as_ref()
                    .map_or(ActionKind::UpdateInformation, |d| operation(d.action).0),
                StepKind::Dispatch,
            ),
            SourceUpdate => (ActionKind::Verify, StepKind::UpdateStatus),
            Refresh => (ActionKind::Verify, StepKind::RequestObservation),
            Evaluation => (ActionKind::Verify, StepKind::Confirm),
            ConflictPersistence => (ActionKind::RecordConflict, StepKind::Persist),
        };
        let mut n = self.node(
            self.reference(&record.identity)
                .expect("root coordination scope"),
            purpose,
            stage,
            record.started,
        );
        if record.phase == Ownership {
            n.step.state = ActivityState::Waiting(WaitReason::Ownership);
        }
        if let Some(dispatch) = &record.dispatch {
            n.direction = operation(dispatch.action).1;
            n.step.item = Some(dispatch.item.clone());
            n.item_kind = dispatch.kind.or(match purpose {
                ActionKind::Upload | ActionKind::Download => Some(FileKind::Regular),
                ActionKind::CreateFolder => Some(FileKind::Directory),
                _ => None,
            });
        }
        n.related = record
            .correlation
            .as_ref()
            .and_then(|r| self.reference(&r.0));
        n
    }
    fn detector(&self, a: &d::Activity) -> Node {
        let key = |id| {
            self.key(
                ActivityModule::Detectors,
                self.0.detectors.value.producer,
                a.generation.0,
                id,
            )
        };
        let purpose = if a.phase == d::Phase::Audit {
            ActionKind::Verify
        } else {
            match a.origin {
                d::Origin::Local => ActionKind::CheckLocal,
                d::Origin::Remote => ActionKind::CheckRemote,
                d::Origin::Shared => ActionKind::Analyze,
            }
        };
        let mut n = self.node(
            key(a.id.0),
            purpose,
            detector_step(a.phase, a.origin == d::Origin::Remote),
            a.started,
        );
        n.step.state = detector_state(a.state);
        n.parent = a.parent.map(|p| key(p.0));
        n.step.item = a.details.item.clone().map(|p| SynchronizationItem {
            item_id: None,
            local_path: Some(p),
            display_name: None,
            remote_id: None,
        });
        n.step.updated = a.updated;
        n.step.progress = detector_progress(&a.details);
        n
    }
    fn operation(&self, a: &o::Activity, session: u64) -> Node {
        let key = |id| self.key(ActivityModule::Operations, session, session, id);
        let (purpose, direction) = match a.execution.kind {
            o::Kind::Execute(action) => operation(action),
            o::Kind::Recover | o::Kind::RecoverItem(_) => (ActionKind::Recover, None),
            o::Kind::RecordConflict => (ActionKind::RecordConflict, None),
        };
        let mut n = self.node(key(a.id.0), purpose, operation_step(a.phase), a.started);
        n.step.started = a.phase_started;
        n.step.id.transition = a.transition;
        n.step.state = op_state(a.state);
        if n.step.kind == StepKind::Transfer
            && a.state == o::State::Running
            && a.updated.duration_since(a.phase_started) >= crate::activity::INTERVAL
        {
            n.step.bytes_per_second = a.bytes_per_second();
        }
        n.step.progress = op_progress(a.phase, a.progress);
        n.step.item = a.execution.item.clone().map(item_id);
        n.step.updated = a.updated;
        n.direction = direction;
        n.parent = a
            .parent
            .map(|p| key(p.0))
            .or_else(|| a.upstream_parent.as_ref().and_then(|r| self.reference(r)))
            .or_else(|| {
                let current = self.0.coordination.as_ref()?;
                (a.execution.id.as_ref()? == &current.dispatch.as_ref()?.id)
                    .then(|| self.reference(&current.identity))
                    .flatten()
            });
        n.related = a.correlation.as_ref().and_then(|r| self.reference(&r.0));
        n
    }
    fn inventory(&self, a: &i::Activity) -> Node {
        use i::Phase::*;
        let kind = match a.phase {
            OpenStorage | Prepare => StepKind::Prepare,
            Acquire | Lease => StepKind::AwaitResource,
            Access | Query | ReadRecords => StepKind::ReadInformation,
            Validate => StepKind::CheckPreconditions,
            Transaction | Apply | Commit => StepKind::Persist,
            Rollback => StepKind::RollBack,
        };
        let purpose = if matches!(a.kind, i::Kind::Write(_)) {
            ActionKind::UpdateInformation
        } else {
            ActionKind::ReadInformation
        };
        let mut n = self.node(
            self.reference(&a.identity).expect("inventory scope"),
            purpose,
            kind,
            a.started,
        );
        n.parent = a.parent.as_ref().and_then(|r| self.reference(r));
        n.related = a.correlation.as_ref().and_then(|r| self.reference(&r.0));
        n.step.updated = a.updated;
        n.step.started = a.phase_started;
        n.step.id.transition = a.transition;
        n.step.state = match a.state {
            i::State::Running => ActivityState::Running,
            i::State::WaitingForMutex => ActivityState::Waiting(WaitReason::Resource),
            i::State::Complete | i::State::NotFound => ActivityState::Finished(Outcome::Completed),
            i::State::Cancelled => ActivityState::Finished(Outcome::Interrupted),
            i::State::Failed
            | i::State::Rejected
            | i::State::Unavailable
            | i::State::RolledBack => ActivityState::Finished(Outcome::Failed),
        };
        if let Some(p) = a.progress {
            n.step.progress = Progress::measured(vec![Quantity {
                unit: Unit::Records,
                processed: p.processed,
                total: p.total,
            }]);
        }
        n
    }
    fn collect(&self) -> Nodes {
        let mut nodes = Nodes::new();
        let mut add = |n: Node| {
            nodes.insert(n.step.id.activity, n);
        };
        if let Some(c) = &self.0.coordination {
            add(self.coordination(c));
        }
        for a in &self.0.detectors.value.current {
            add(self.detector(a));
        }
        if let Some(s) = &self.0.operations.value {
            for a in &s.current {
                add(self.operation(a, s.session));
            }
        }
        for a in &self.0.inventory.value.current {
            if self.reference(&a.identity).is_some() {
                add(self.inventory(a));
            }
        }
        for a in &self.0.analyzer.value.current {
            let Some(id) = self.reference(&a.reference) else {
                continue;
            };
            let mut n = self.node(id, ActionKind::Analyze, StepKind::Analyze, a.started);
            n.step.item = Some(a.item.display.clone());
            n.parent = a.context.parent.as_ref().and_then(|r| self.reference(r));
            n.related = a
                .context
                .correlation
                .as_ref()
                .and_then(|r| self.reference(&r.0));
            n.item_kind = a.item.kind;
            n.analysis_origin = Some(a.item.origin);
            add(n);
        }
        let work = &self.0.work;
        if let Some(started) = work.verification_started {
            let mut waits = work.pending.iter().filter_map(|p| match p.issue.kind {
                crate::SynchronizationIssueKind::DeferredFor(
                    w @ SynchronizationWait::ItemVerification { .. },
                ) => Some((w, &p.item)),
                _ => None,
            });
            let first = waits.next();
            let single = first.filter(|_| waits.next().is_none());
            let wait = match single {
                Some((w, _)) => WaitReason::Confirmation(w),
                None => match (work.verification.local_read, work.verification.remote_read) {
                    (true, false) => {
                        WaitReason::Confirmation(SynchronizationWait::RemoteObservation)
                    }
                    (false, true) => {
                        WaitReason::Confirmation(SynchronizationWait::LocalObservation)
                    }
                    (false, false) => {
                        WaitReason::Confirmation(SynchronizationWait::FreshObservations)
                    }
                    (true, true) => WaitReason::Verification,
                },
            };
            let id = ActivityKey {
                session: self.0.session,
                namespace: Namespace::Verification,
                producer: 0,
                generation: 0,
                serial: work.verification_episode,
            };
            let mut n = self.node(id, ActionKind::Verify, StepKind::AwaitConfirmation, started);
            n.step.state = ActivityState::Waiting(wait);
            n.step.item = single.map(|(_, item)| item.clone());
            add(n);
        }
        nodes
    }
    fn results(&self) -> Vec<ActionResult> {
        let mut recent = Vec::new();
        for c in self.0.results.iter() {
            if let (Some(d), Some(finished)) = (&c.dispatch, c.ended) {
                let outcome = match d.outcome {
                    Some(DispatchStatus::Succeeded) => Outcome::Confirmed,
                    Some(DispatchStatus::Failed) => Outcome::Failed,
                    Some(DispatchStatus::Skipped) => Outcome::Skipped,
                    Some(DispatchStatus::Unconfirmed) => Outcome::Unconfirmed,
                    None => Outcome::Interrupted,
                };
                recent.push(ActionResult {
                    id: self.reference(&c.identity).unwrap(),
                    kind: operation(d.action).0,
                    item: Some(d.item.clone()),
                    finished,
                    outcome,
                });
            }
        }
        let mut terminal = |n: Node| {
            if let ActivityState::Finished(outcome) = n.step.state {
                recent.push(ActionResult {
                    id: n.step.id.activity,
                    kind: n.purpose,
                    item: n.step.item,
                    finished: n.step.updated,
                    outcome,
                });
            }
        };
        for a in &self.0.detectors.value.recent {
            if a.parent.is_none() {
                terminal(self.detector(a));
            }
        }
        for a in &self.0.inventory.value.recent {
            if a.parent.is_none() && self.reference(&a.identity).is_some() {
                terminal(self.inventory(a));
            }
        }
        if let Some(s) = &self.0.operations.value {
            for a in &s.recent {
                if a.parent.is_some() || matches!(a.execution.kind, o::Kind::Execute(_)) {
                    continue;
                }
                let mut node = self.operation(a, s.session);
                if let Some(parent) = &a.upstream_parent {
                    let Some(owner) = self.0.recent.iter().find(|c| c.identity == *parent) else {
                        continue;
                    };
                    node.step.id.activity = self.reference(&owner.identity).unwrap();
                }
                terminal(node);
            }
        }
        recent.sort_by_key(|r| (std::cmp::Reverse(r.finished), r.id));
        let mut seen = std::collections::BTreeSet::new();
        recent.retain(|r| seen.insert(r.id));
        recent.truncate(64);
        recent
    }

    fn actions(&self, previous: Option<&RootView>) -> (Vec<Arc<Action>>, Vec<UnattachedStep>) {
        if self.0.lifecycle == c::Lifecycle::Closed {
            return (vec![], vec![]);
        }
        let nodes = self.collect();
        let mut unattached = Vec::new();
        let mut groups = BTreeMap::<ActivityKey, Vec<(usize, &Node)>>::new();
        for node in nodes.values() {
            let mut root = node;
            let mut depth = 0;
            while let Some(parent) = root.parent.and_then(|id| nodes.get(&id)) {
                depth += 1;
                if depth > nodes.len() {
                    break;
                }
                root = parent;
            }
            if let Some(parent) = root.parent {
                // Sampling can straddle a producer transition. Keep known child work visible
                // without manufacturing a new top-level action or reviving a terminal one.
                if !self
                    .0
                    .results
                    .iter()
                    .any(|r| self.reference(&r.identity) == Some(parent))
                {
                    unattached.push(UnattachedStep {
                        parent: node.parent.unwrap_or(parent),
                        step: node.step.clone(),
                    });
                }
                continue;
            }
            groups
                .entry(root.step.id.activity)
                .or_default()
                .push((depth, node));
        }
        let mut actions = Vec::new();
        for (id, mut group) in groups {
            let root = &nodes[&id];
            group.sort_by_key(|(depth, n)| {
                let priority = match n.step.kind {
                    StepKind::Transfer => 0,
                    StepKind::Prepare | StepKind::ReadLocal | StepKind::ReadRemote => 2,
                    _ => 1,
                };
                (
                    std::cmp::Reverse(*depth),
                    priority,
                    n.step.started,
                    n.step.id,
                )
            });
            let current = group[0].1;
            let steps: Vec<_> = group.iter().map(|(_, n)| n.step.clone()).collect();
            let started = root.started;
            let mut updated = steps.iter().map(|s| s.updated).max().unwrap_or(started);
            if let Some(old) = previous.and_then(|v| v.actions.iter().find(|a| a.id == id)) {
                updated = updated.max(old.updated);
                if old.current_step().map(|s| s.id) != Some(current.step.id)
                    || old.state != current.step.state
                {
                    updated = updated.max(self.0.at);
                }
            }
            let last_transfer = self.0.operations.value.as_ref().and_then(|s| {
                let dispatch = self
                    .0
                    .coordination
                    .as_ref()
                    .filter(|c| self.reference(&c.identity) == Some(id))
                    .and_then(|c| c.dispatch.as_ref());
                s.recent
                    .iter()
                    .rev()
                    .find(|a| {
                        operation_step(a.phase) == StepKind::Transfer
                            && (dispatch.is_some_and(|d| a.execution.id.as_ref() == Some(&d.id))
                                || group.iter().any(|(_, n)| {
                                    a.parent.is_some_and(|p| {
                                        n.step.id.activity
                                            == self.key(
                                                ActivityModule::Operations,
                                                s.session,
                                                s.session,
                                                p.0,
                                            )
                                    })
                                }))
                    })
                    .and_then(|a| {
                        let step = self.operation(a, s.session).step;
                        if let ActivityState::Finished(outcome) = step.state {
                            Some(CompletedStep { step, outcome })
                        } else {
                            None
                        }
                    })
            });
            // Only a source's own counters may describe its overall collection.
            let progress = if matches!(
                root.purpose,
                ActionKind::CheckLocal | ActionKind::CheckRemote
            ) && !root.step.progress.quantities.is_empty()
            {
                Progress {
                    coverage: Coverage::Partial,
                    primary: root.step.progress.primary,
                    quantities: root.step.progress.quantities.clone(),
                }
            } else {
                Progress::empty(Coverage::Indeterminate)
            };
            actions.push(Arc::new(Action {
                id,
                account: self.0.scope.account.clone(),
                root: self.0.scope.root.clone(),
                session: self.0.session,
                kind: root.purpose,
                item: root
                    .step
                    .item
                    .clone()
                    .or_else(|| group.iter().find_map(|(_, n)| n.step.item.clone())),
                analysis_origin: group.iter().find_map(|(_, n)| n.analysis_origin),
                item_kind: root
                    .item_kind
                    .or_else(|| group.iter().find_map(|(_, n)| n.item_kind)),
                direction: root.direction,
                state: current.step.state,
                started,
                updated,
                steps,
                progress,
                last_transfer,
                related: root
                    .related
                    .or_else(|| group.iter().find_map(|(_, n)| n.related)),
            }));
        }
        (actions, unattached)
    }
}
fn item_id(id: ItemId) -> SynchronizationItem {
    SynchronizationItem {
        item_id: Some(id),
        local_path: None,
        display_name: None,
        remote_id: None,
    }
}

pub(super) fn rank(a: &Action) -> u8 {
    use ActionKind::*;
    let waiting = matches!(a.state, ActivityState::Waiting(_));
    match a.kind {
        Upload | Download | CreateFolder | Move | Rename | Trash | ProjectShortcut => 0,
        Recover | RecordConflict => 1,
        _ if waiting => 5,
        CheckLocal | CheckRemote | Analyze | Verify => 2,
        UpdateInformation => 3,
        ReadInformation | Prepare => 4,
    }
}
pub(crate) fn featured(
    actions: &[Arc<Action>],
    previous: Option<ActivityKey>,
) -> Option<Arc<Action>> {
    actions
        .iter()
        .min_by_key(|a| {
            (
                rank(a),
                matches!(a.state, ActivityState::Waiting(_)),
                Some(a.id) != previous,
                a.current_step()
                    .is_none_or(|s| s.progress.quantities.is_empty()),
                a.started,
                a.id,
            )
        })
        .cloned()
}

/// An in-progress capture is incomplete evidence, not a reported access failure.
/// Source admission keeps its original waits; this distinction only affects presentation.
fn sources_available(work: &c::Functional) -> bool {
    work.source_issues.iter().all(|(source, issue)| {
        issue.as_ref().is_none_or(|issue| {
            work.reading_sources.contains(source)
                && matches!(
                    (source, issue.kind),
                    (
                        d::Source::Local,
                        crate::SynchronizationIssueKind::DeferredFor(
                            SynchronizationWait::LocalObservation
                        )
                    ) | (
                        d::Source::Remote,
                        crate::SynchronizationIssueKind::DeferredFor(
                            SynchronizationWait::RemoteObservation
                        )
                    )
                )
        })
    })
}

pub(crate) fn project_root(root: &c::RootSnapshot, previous: Option<&RootView>) -> RootView {
    let input = Input(root);
    let (actions, unattached_steps) = input.actions(previous);
    let featured = featured(
        &actions,
        previous.and_then(|v| v.featured.as_ref()).map(|a| a.id),
    );
    let lifecycle = match root.lifecycle {
        c::Lifecycle::Starting => Lifecycle::Starting,
        c::Lifecycle::Active => Lifecycle::Active,
        c::Lifecycle::Stopping => Lifecycle::Stopping,
        c::Lifecycle::Closed => Lifecycle::Closed,
    };
    let work = &root.work;
    let fresh = root
        .audit
        .as_ref()
        .filter(|proof| proof.horizon == root.horizon && proof.audit.epoch == root.epoch);
    let available = sources_available(work)
        && !matches!(
            root.state,
            c::FunctionalState::Unavailable | c::FunctionalState::Failed
        );
    let unconfirmed = work.recovery_required
        || work.unconfirmed
        || root.operations.value.as_ref().is_some_and(|s| {
            s.current.iter().any(|a| {
                matches!(a.effect, o::Effect::Applied | o::Effect::Uncertain)
                    || a.effect == o::Effect::Verified && !a.effect_persisted
            })
        })
        || fresh.is_some_and(|p| p.audit.unconfirmed_operations > 0);
    let attention = Attention {
        conflicts: work
            .conflicts
            .max(fresh.map_or(0, |p| p.audit.unresolved_conflicts)),
        pending: work.pending_count,
        failures: usize::from(root.state == c::FunctionalState::Failed && work.failures == 0)
            + work.failures
            + work
                .source_issues
                .values()
                .flatten()
                .filter(|i| {
                    matches!(
                        i.kind,
                        crate::SynchronizationIssueKind::OperationFailed
                            | crate::SynchronizationIssueKind::InvalidInput
                            | crate::SynchronizationIssueKind::WorkerFailed
                    )
                })
                .count(),
        intervention: work.intervention || work.recovery_required,
        unconfirmed_effects: unconfirmed,
    };
    // A conflict decision invalidates convergence before its durable write. Persisting
    // facts is distinct from monitoring and from a material operation on either replica.
    let busy = root
        .coordination
        .as_ref()
        .is_some_and(|c| c.phase == c::Phase::ConflictPersistence)
        || actions.iter().any(|a| rank(a) <= 1)
        || work.plan.is_some()
        || root.queued_commands.is_some_and(|n| n > 0);
    let convergence = if !available
        || root.audit_failed
        || matches!(lifecycle, Lifecycle::Stopping | Lifecycle::Closed)
    {
        Convergence::CannotConfirm
    } else if busy || work.awaiting_refresh || attention.required() || work.blocked_count > 0 {
        Convergence::Pending
    } else if root.audit_running {
        Convergence::Checking
    } else if let Some(proof) = fresh {
        if proof.audit.initial_complete {
            Convergence::Confirmed
        } else if proof.audit.coverage_complete {
            Convergence::Pending
        } else {
            Convergence::CannotConfirm
        }
    } else if root.audit.is_some() {
        Convergence::Stale
    } else {
        Convergence::Unverified
    };
    let operational = if actions.iter().any(|a| a.state == ActivityState::Running)
        || unattached_steps
            .iter()
            .any(|s| s.step.state == ActivityState::Running)
    {
        Operational::Working
    } else if !actions.is_empty()
        || !unattached_steps.is_empty()
        || lifecycle == Lifecycle::Active && (work.awaiting_refresh || work.blocked_count > 0)
    {
        Operational::Waiting
    } else {
        Operational::Idle
    };
    let mut state = State {
        lifecycle,
        operational,
        convergence,
        available,
        attention,
        functional: Functional::NotEstablished,
        summary: Summary::Unverified,
    };
    classify(&mut state, &actions);
    let mut progress = Progress::empty(if lifecycle == Lifecycle::Closed {
        Coverage::Unavailable
    } else {
        Coverage::Indeterminate
    });
    if let Some(p) = &work.plan {
        progress.quantities.push(Quantity {
            unit: Unit::PlanOperations,
            processed: p.confirmed as u64,
            total: Some(p.total as u64),
        });
    }
    if root.analyzer.value.totals.completed > 0 {
        progress.quantities.push(Quantity {
            unit: Unit::Analyses,
            processed: root.analyzer.value.totals.completed,
            total: None,
        });
    }
    if lifecycle != Lifecycle::Closed
        && (!progress.quantities.is_empty()
            || actions
                .iter()
                .any(|a| a.steps.iter().any(|s| !s.progress.quantities.is_empty())))
    {
        progress.coverage = Coverage::Partial;
    }
    RootView {
        updated: root.at,
        audit_in_progress: root.audit_running,
        account: root.scope.account.clone(),
        root: root.scope.root.clone(),
        session: root.session,
        revision: root.revision,
        state,
        actions,
        featured,
        progress,
        pending: work.pending.clone(),
        unattached_steps,
        source_waits: work
            .source_issues
            .values()
            .flatten()
            .filter_map(|i| match i.kind {
                crate::SynchronizationIssueKind::DeferredFor(w) => Some(w),
                _ => None,
            })
            .collect(),
        recent: input.results(),
        audit: root.audit.as_ref().map(|p| AuditHorizon {
            current: fresh.is_some()
                && !matches!(lifecycle, Lifecycle::Closed | Lifecycle::Stopping),
            epoch: p.audit.epoch,
            capture_revision: p.horizon,
            checked: p.requested,
            complete: p.audit.initial_complete,
            coverage_complete: p.audit.coverage_complete,
            converged_items: p.audit.converged_items,
            ignored_items: p.audit.ignored_items,
            preferences: p.audit.preferences,
            inventory_items: p.audit.inventory_items,
            unresolved_conflicts: p.audit.unresolved_conflicts,
            unconfirmed_operations: p.audit.unconfirmed_operations,
        }),
    }
}

pub(crate) fn classify(state: &mut State, actions: &[Arc<Action>]) {
    state.functional = if !state.available {
        Functional::Unavailable
    } else if matches!(state.lifecycle, Lifecycle::Stopping | Lifecycle::Closed) {
        Functional::Interrupted
    } else if actions.iter().any(|a| rank(a) <= 1) {
        Functional::Synchronizing
    } else if state.convergence == Convergence::Confirmed {
        // Background observation does not supersede confirmed convergence.
        Functional::Converged
    } else if state.operational == Operational::Working
        || state.convergence == Convergence::Checking
    {
        Functional::Checking
    } else {
        Functional::NotEstablished
    };
    state.summary = match (state.available, state.lifecycle) {
        (false, _) => Summary::Unavailable,
        (_, Lifecycle::NotStarted) => Summary::NotStarted,
        (_, Lifecycle::Starting) => Summary::Starting,
        (_, Lifecycle::Stopping) => Summary::Stopping,
        (_, Lifecycle::Closed) => Summary::Stopped,
        (_, Lifecycle::Active) => match state.functional {
            Functional::Synchronizing => Summary::Synchronizing,
            _ if state.attention.has_problem() => Summary::NeedsAttention,
            Functional::Checking => Summary::Checking,
            Functional::Converged => Summary::Synchronized,
            _ if state.operational == Operational::Waiting => Summary::Waiting,
            _ => Summary::Unverified,
        },
    };
}

#[cfg(test)]
mod summary_tests {
    use super::*;

    #[test]
    fn active_source_reads_are_neutral_but_failed_reads_remain_unavailable() {
        use crate::{SynchronizationIssue, SynchronizationIssueKind as I};
        let mut work = c::Functional::default();
        for (source, wait) in [
            (d::Source::Local, SynchronizationWait::LocalObservation),
            (d::Source::Remote, SynchronizationWait::RemoteObservation),
        ] {
            work.source_issues.insert(
                source,
                Some(SynchronizationIssue {
                    kind: I::DeferredFor(wait),
                    retryable: true,
                }),
            );
            assert!(!sources_available(&work));
            work.reading_sources.insert(source);
            assert!(sources_available(&work));
            work.source_issues.insert(
                source,
                Some(SynchronizationIssue {
                    kind: I::WorkerFailed,
                    retryable: false,
                }),
            );
            assert!(!sources_available(&work));
            work.source_issues.insert(source, None);
        }
    }

    #[test]
    fn background_work_preserves_confirmed_or_failed_global_status() {
        let mut state = State {
            lifecycle: Lifecycle::Active,
            operational: Operational::Working,
            convergence: Convergence::Confirmed,
            available: true,
            attention: Attention::default(),
            functional: Functional::NotEstablished,
            summary: Summary::Unverified,
        };
        classify(&mut state, &[]);
        assert_eq!(state.summary, Summary::Synchronized);
        state.attention.failures = 1;
        classify(&mut state, &[]);
        assert_eq!(state.summary, Summary::NeedsAttention);
        state.convergence = Convergence::Checking;
        classify(&mut state, &[]);
        assert_eq!(state.summary, Summary::NeedsAttention);
        state.attention = Attention::default();
        classify(&mut state, &[]);
        assert_eq!(state.summary, Summary::Checking);
        state.operational = Operational::Waiting;
        state.convergence = Convergence::Unverified;
        classify(&mut state, &[]);
        assert_ne!(state.summary, Summary::Synchronized);
    }

    #[test]
    fn pending_verification_does_not_claim_a_problem() {
        let mut state = State {
            lifecycle: Lifecycle::Active,
            operational: Operational::Waiting,
            convergence: Convergence::Pending,
            available: true,
            attention: Attention {
                pending: 2,
                unconfirmed_effects: true,
                ..Attention::default()
            },
            functional: Functional::NotEstablished,
            summary: Summary::Unverified,
        };
        assert!(state.attention.required());
        assert!(!state.attention.has_problem());
        classify(&mut state, &[]);
        assert_eq!(state.summary, Summary::Waiting);

        state.attention.intervention = true;
        classify(&mut state, &[]);
        assert_eq!(state.summary, Summary::NeedsAttention);
    }
}
