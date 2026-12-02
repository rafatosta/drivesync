//! Interpretation and retention of activity samples, independent of GTK widgets.
use drivesync_engine::{sync_view::*, AccountId};
use std::{collections::BTreeMap, time::Instant};

const KINDS: [(ActionKind, StepKind); 3] = [
    (ActionKind::CheckLocal, StepKind::ReadLocal),
    (ActionKind::CheckRemote, StepKind::ReadRemote),
    (ActionKind::Analyze, StepKind::Analyze),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::ui::dashboard) enum ActivityStatus {
    #[default]
    Unknown,
    Idle,
    Running,
    Interrupted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui::dashboard) struct Count {
    pub(in crate::ui::dashboard) unit: Unit,
    pub(in crate::ui::dashboard) value: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::ui::dashboard) struct ActivityData {
    pub(in crate::ui::dashboard) count: Option<Count>,
    pub(in crate::ui::dashboard) partial: bool,
    pub(in crate::ui::dashboard) status: ActivityStatus,
}

pub(in crate::ui::dashboard) type SyncActivitiesData = [ActivityData; 3];

#[derive(Default)]
struct AccountActivities {
    session: Option<u64>,
    data: SyncActivitiesData,
    count_sessions: [Option<u64>; 3],
    count_times: [Option<Instant>; 3],
    last_sample: [Option<Instant>; 3],
    ids: [Option<ActivityKey>; 3],
    last_analyses: u64,
}

struct Sample<'a> {
    id: ActivityKey,
    state: ActivityState,
    updated: Instant,
    progress: Vec<&'a Progress>,
}

fn count(kind: ActionKind, progress: &[&Progress]) -> Option<Count> {
    let units: &[Unit] = match kind {
        ActionKind::CheckLocal => &[
            Unit::EntriesVisited,
            Unit::EntriesCompleted,
            Unit::ItemsChecked,
        ],
        ActionKind::CheckRemote => &[Unit::ItemsCollected],
        ActionKind::Analyze => &[Unit::Analyses],
        _ => &[],
    };
    units.iter().find_map(|unit| {
        progress.iter().find_map(|p| {
            p.primary
                .into_iter()
                .chain(p.quantities.iter().copied())
                .find(|q| q.unit == *unit)
                .map(|q| Count {
                    unit: q.unit,
                    value: q.processed,
                })
        })
    })
}

fn activity_step(kind: ActionKind, owner: Option<ActionKind>, progress: &Progress) -> bool {
    // ReadLocal and Analyze are also used by operations and other detector phases.
    owner == Some(kind) || count(kind, &[progress]).is_some()
}

fn status(state: ActivityState, previous: ActivityStatus) -> ActivityStatus {
    match state {
        ActivityState::Running => ActivityStatus::Running,
        ActivityState::Finished(Outcome::Completed | Outcome::Confirmed) => ActivityStatus::Idle,
        ActivityState::Finished(Outcome::Failed | Outcome::Interrupted) => {
            ActivityStatus::Interrupted
        }
        ActivityState::Waiting(
            WaitReason::Authorization
            | WaitReason::Provider
            | WaitReason::LocalIo
            | WaitReason::Ownership
            | WaitReason::Retry,
        ) => ActivityStatus::Interrupted,
        ActivityState::Waiting(WaitReason::NextObservation) if previous == ActivityStatus::Idle => {
            ActivityStatus::Idle
        }
        _ => ActivityStatus::Unknown,
    }
}

impl AccountActivities {
    fn update(&mut self, view: &AccountView) {
        let root = view
            .root
            .as_deref()
            .filter(|root| root.account == view.account);
        if let Some(root) = root {
            if self.session != Some(root.session) {
                let counts = self.data.map(|data| data.count);
                let count_sessions = self.count_sessions;
                let count_times = self.count_times;
                *self = Self {
                    session: Some(root.session),
                    count_sessions,
                    count_times,
                    ..Self::default()
                };
                for (data, count) in self.data.iter_mut().zip(counts) {
                    data.count = count;
                }
            }
        }
        for (index, (kind, step_kind)) in KINDS.into_iter().enumerate() {
            let mut samples = Vec::new();
            for action in root
                .into_iter()
                .flat_map(|root| &root.actions)
                .filter(|action| action.account == view.account)
            {
                if action.kind == kind {
                    samples.push(Sample {
                        id: action.id,
                        state: action.state,
                        updated: action.updated,
                        progress: std::iter::once(&action.progress)
                            .chain(
                                action
                                    .steps
                                    .iter()
                                    .filter(|s| s.kind == step_kind)
                                    .map(|s| &s.progress),
                            )
                            .collect(),
                    });
                }
                for step in action.steps.iter().filter(|s| {
                    s.kind == step_kind && activity_step(kind, Some(action.kind), &s.progress)
                }) {
                    samples.push(Sample {
                        // Recent results retain the top-level source action, not its child steps.
                        id: if action.kind == kind {
                            action.id
                        } else {
                            step.id.activity
                        },
                        state: step.state,
                        updated: step.updated,
                        progress: vec![&step.progress],
                    });
                }
            }
            if let Some(root) = root {
                for orphan in root.unattached_steps.iter().filter(|s| {
                    s.step.kind == step_kind && activity_step(kind, None, &s.step.progress)
                }) {
                    let step = &orphan.step;
                    samples.push(Sample {
                        id: step.id.activity,
                        state: step.state,
                        updated: step.updated,
                        progress: vec![&step.progress],
                    });
                }
            }
            let sample = samples
                .iter()
                .max_by_key(|s| (s.state == ActivityState::Running, s.updated));
            let data = &mut self.data[index];
            let was_interrupted = data.status == ActivityStatus::Interrupted;
            let has_sample = sample.is_some();
            let mut has_result = false;
            if let Some(sample) = sample {
                self.last_sample[index] = Some(sample.updated);
                self.ids[index] = Some(sample.id);
                data.status = status(sample.state, data.status);
                let value = count(kind, &sample.progress)
                    .map(|value| (sample.updated, value))
                    .or_else(|| {
                        samples
                            .iter()
                            .filter(|other| other.id == sample.id)
                            .filter_map(|other| {
                                count(kind, &other.progress).map(|value| (other.updated, value))
                            })
                            .max_by_key(|(updated, _)| *updated)
                    });
                if let Some((updated, value)) = value {
                    if self.count_sessions[index] != self.session
                        || self.count_times[index].is_none_or(|old| updated >= old)
                    {
                        data.count = Some(value);
                        self.count_sessions[index] = self.session;
                        self.count_times[index] = Some(updated);
                    }
                }
            } else if let Some(result) = root.and_then(|root| {
                root.recent.iter().find(|r| {
                    r.kind == kind
                        && self.ids[index].is_none_or(|id| id == r.id)
                        && self.last_sample[index].is_none_or(|last| r.finished >= last)
                })
            }) {
                has_result = true;
                data.status = status(ActivityState::Finished(result.outcome), data.status);
            } else if matches!(
                data.status,
                ActivityStatus::Running | ActivityStatus::Interrupted
            ) {
                // Disappearance proves neither completion nor a continuing blockage.
                data.status = ActivityStatus::Unknown;
            }
            // Root analyses are already consolidated; never add action or step counts to them.
            if kind == ActionKind::Analyze {
                if let Some(value) = root.and_then(|root| count(kind, &[&root.progress])) {
                    // This root counter contains completed Analyzer decisions, not starts.
                    if value.value > self.last_analyses
                        && !has_sample
                        && !has_result
                        && !was_interrupted
                    {
                        data.status = ActivityStatus::Idle;
                    }
                    self.last_analyses = value.value;
                    data.count = Some(value);
                    self.count_sessions[index] = self.session;
                    self.count_times[index] = root.map(|root| root.updated);
                }
            }
        }
    }
}

/// Owns per-account retention and discards accounts absent from the global roster.
#[derive(Default)]
pub(in crate::ui::dashboard) struct ActivitiesTracker {
    accounts: BTreeMap<AccountId, AccountActivities>,
}
impl ActivitiesTracker {
    pub(in crate::ui::dashboard) fn account(&mut self, view: &AccountView) -> SyncActivitiesData {
        self.accounts.retain(|id, _| id == &view.account);
        let account = self.accounts.entry(view.account.clone()).or_default();
        account.update(view);
        account.data
    }

    pub(in crate::ui::dashboard) fn global(&mut self, view: &EngineView) -> SyncActivitiesData {
        self.accounts.retain(|id, _| view.accounts.contains_key(id));
        for (id, account) in &view.accounts {
            let data = self.accounts.entry(id.clone()).or_default();
            if *id == account.account {
                data.update(account);
            } else {
                *data = AccountActivities::default();
            }
        }
        aggregate(self.accounts.values().map(|account| &account.data))
    }

    /// Merge newer account counts from the global subscriber without sharing its state.
    pub(in crate::ui::dashboard) fn supplement(
        &mut self,
        view: &AccountView,
        global: &Self,
    ) -> SyncActivitiesData {
        let account = self.accounts.entry(view.account.clone()).or_default();
        let source = global.accounts.get(&view.account);
        let session = view
            .root
            .as_ref()
            .filter(|root| root.account == view.account)
            .map(|root| root.session);
        if let Some(source) = source.filter(|source| {
            session.is_some() && source.session == session && account.session == session
        }) {
            for (index, (target, observed)) in account.data.iter_mut().zip(source.data).enumerate()
            {
                if source.count_sessions[index] == session
                    && source.count_times[index].is_some()
                    && (target.count.is_none()
                        || account.count_sessions[index] != session
                        || source.count_times[index] > account.count_times[index])
                {
                    target.count = observed.count;
                    account.count_sessions[index] = source.count_sessions[index];
                    account.count_times[index] = source.count_times[index];
                }
            }
        }
        account.data
    }
}

fn aggregate<'a>(accounts: impl Iterator<Item = &'a SyncActivitiesData>) -> SyncActivitiesData {
    let accounts: Vec<_> = accounts.collect();
    std::array::from_fn(|index| {
        let mut result = ActivityData::default();
        let mut complete = !accounts.is_empty();
        let mut all_idle = !accounts.is_empty();
        let mut running = false;
        let mut interrupted = false;
        let mut overflow = false;
        for account in &accounts {
            let data = account[index];
            running |= data.status == ActivityStatus::Running;
            interrupted |= data.status == ActivityStatus::Interrupted;
            all_idle &= data.status == ActivityStatus::Idle;
            match (result.count, data.count) {
                (None, Some(value)) => result.count = Some(value),
                (Some(current), Some(value)) if current.unit == value.unit => {
                    if let Some(sum) = current.value.checked_add(value.value) {
                        result.count = Some(Count {
                            value: sum,
                            ..current
                        });
                    } else {
                        overflow = true;
                    }
                }
                _ => complete = false,
            }
        }
        result.partial = !complete && result.count.is_some();
        if overflow {
            // Do not display a saturated value as a meaningful total.
            result.count = None;
            result.partial = false;
        }
        result.status = if running {
            ActivityStatus::Running
        } else if interrupted {
            ActivityStatus::Interrupted
        } else if all_idle {
            ActivityStatus::Idle
        } else {
            ActivityStatus::Unknown
        };
        result
    })
}

#[cfg(test)]
mod tests;
