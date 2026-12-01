//! Functional presentation for the selected account card, independent of activity rows.
use super::{labels, presentation::*};
use drivesync_engine::sync_view::*;
use gettextrs::gettext;

pub(super) struct CardText {
    pub icon: &'static str,
    pub title: String,
    pub item: String,
    pub progress: CardMeasurement,
}

#[derive(Default)]
pub(super) struct CardMeasurement {
    pub text: String,
    pub secondary: String,
    pub fraction: Option<f64>,
    pub inactive: bool,
}

// Only file effects justify an operation title; observers and bookkeeping do not.
fn is_file_operation(kind: ActionKind) -> bool {
    matches!(
        kind,
        ActionKind::Download
            | ActionKind::Upload
            | ActionKind::CreateFolder
            | ActionKind::Move
            | ActionKind::Rename
            | ActionKind::Trash
            | ActionKind::ProjectShortcut
            | ActionKind::RecordConflict
            | ActionKind::Recover
    )
}

fn description(kind: ActionKind) -> String {
    gettext(match kind {
        ActionKind::Prepare => "Initializing account resources",
        ActionKind::CheckLocal => "Looking for changes in local storage",
        ActionKind::CheckRemote => "Looking for changes in remote storage",
        ActionKind::Analyze => "Comparing local and remote files",
        ActionKind::Recover => "Checking previous operations",
        ActionKind::Verify => "Checking file consistency",
        ActionKind::UpdateInformation => "Updating synchronization records",
        ActionKind::ReadInformation => "Reading synchronization records",
        ActionKind::Download => "Downloading file content",
        ActionKind::Upload => "Uploading file content",
        ActionKind::CreateFolder => "Creating a folder",
        ActionKind::Move => "Moving a file or folder",
        ActionKind::Rename => "Renaming a file or folder",
        ActionKind::Trash => "Moving a file or folder to trash",
        ActionKind::ProjectShortcut => "Creating an item shortcut",
        ActionKind::RecordConflict => "Recording a synchronization conflict",
        _ => "Processing file changes",
    })
}

pub(super) fn icon(kind: ActionKind) -> &'static str {
    match kind {
        ActionKind::Download => "folder-download-symbolic",
        ActionKind::Upload => "document-send-symbolic",
        ActionKind::CreateFolder => "folder-new-symbolic",
        ActionKind::Move => "folder-symbolic",
        ActionKind::Rename => "document-edit-symbolic",
        ActionKind::Trash => "user-trash-symbolic",
        ActionKind::ProjectShortcut => "insert-link-symbolic",
        ActionKind::RecordConflict => "dialog-warning-symbolic",
        ActionKind::CheckLocal
        | ActionKind::CheckRemote
        | ActionKind::Verify
        | ActionKind::Analyze
        | ActionKind::ReadInformation => "edit-find-symbolic",
        ActionKind::Prepare | ActionKind::Recover | ActionKind::UpdateInformation => {
            "view-refresh-symbolic"
        }
        _ => "view-refresh-symbolic",
    }
}

fn functional_unit(kind: ActionKind, unit: Unit) -> bool {
    match kind {
        ActionKind::Download => unit == Unit::BytesReceived,
        ActionKind::Upload => {
            matches!(unit, Unit::BytesSubmitted | Unit::BytesSubmittedThisAttempt)
        }
        ActionKind::CheckLocal => matches!(unit, Unit::EntriesCompleted | Unit::ItemsChecked),
        ActionKind::CheckRemote => unit == Unit::ItemsCollected,
        ActionKind::Analyze => unit == Unit::Analyses,
        ActionKind::Recover => unit == Unit::RecoveryRecords,
        ActionKind::Verify => unit == Unit::ItemsChecked,
        _ => false,
    }
}

pub(super) fn measurement(
    kind: ActionKind,
    progress: &Progress,
    speed: Option<u64>,
    running: bool,
) -> CardMeasurement {
    let primary = progress
        .primary
        .into_iter()
        .chain(progress.quantities.iter().copied())
        .filter(|q| functional_unit(kind, q.unit))
        .min_by_key(|q| {
            !q.total
                .is_some_and(|total| total > 0 && q.processed <= total)
        });
    let fraction = primary.and_then(|q| {
        q.total
            .filter(|&t| t > 0 && q.processed <= t)
            .map(|t| q.processed as f64 / t as f64)
    });
    let text = primary
        .map(|q| {
            if matches!(kind, ActionKind::Download | ActionKind::Upload) {
                return quantity(q);
            }
            let count = number(q.processed);
            let plural = u32::try_from(q.processed).unwrap_or(u32::MAX);
            let template = match kind {
                ActionKind::CheckRemote => {
                    gettextrs::ngettext("{count} item found", "{count} items found", plural)
                }
                ActionKind::Analyze => {
                    gettextrs::ngettext("{count} item analyzed", "{count} items analyzed", plural)
                }
                ActionKind::Recover => gettextrs::ngettext(
                    "{count} record processed",
                    "{count} records processed",
                    plural,
                ),
                _ => gettextrs::ngettext("{count} item checked", "{count} items checked", plural),
            };
            let count = if kind == ActionKind::Verify {
                q.total.map_or(count.clone(), |t| {
                    gettext("{done} of {total}")
                        .replace("{done}", &count)
                        .replace("{total}", &number(t))
                })
            } else {
                count
            };
            template.replace("{count}", &count)
        })
        .unwrap_or_default();
    let mut secondary = Vec::new();
    if let Some(speed) = speed.filter(|_| running && primary.is_some_and(|q| q.processed > 0)) {
        secondary.push(gettext("{size}/s").replace("{size}", &gtk::glib::format_size(speed)));
    }
    if let Some(fraction) = fraction {
        secondary.push(
            gettext("{percent}%").replace("{percent}", &number((fraction * 100.0).round() as u64)),
        );
    }
    let mut value = CardMeasurement {
        text,
        secondary: secondary.join(" · "),
        fraction,
        inactive: false,
    };
    if !running {
        value.fraction = None;
    }
    value
}

fn active_transfer_measurement(
    action: ActionKind,
    kind: StepKind,
    state: ActivityState,
    progress: &Progress,
    speed: Option<u64>,
) -> Option<CardMeasurement> {
    if kind != StepKind::Transfer || matches!(state, ActivityState::Finished(_)) {
        return None;
    }
    // Waiting for the next response is part of a live transfer, not its completion.
    Some(measurement(
        action,
        progress,
        speed.filter(|_| state == ActivityState::Running),
        true,
    ))
}

impl CardText {
    pub fn from_view(view: &AccountView) -> Self {
        let root = view.root.as_ref().filter(|r| r.account == view.account);
        let actions = root
            .into_iter()
            .flat_map(|r| &r.actions)
            .filter(|a| a.account == view.account);
        if root.is_none()
            && !view.state.available
            && view.state.lifecycle == Lifecycle::Active
            && view.state.operational == Operational::Idle
        {
            return Self::from_state(&view.state);
        }
        let mut state = view.state.clone();
        // Pending evidence is a wait, never proof of active work or convergence.
        if root.is_some_and(|r| !r.pending.is_empty() || !r.source_waits.is_empty()) {
            state.convergence = Convergence::Pending;
            state.operational = Operational::Waiting;
        }
        // A running audit does not invalidate its still-current successful predecessor.
        // Never retain a proof across a changed capture revision or effect epoch.
        if state.available
            && !state.attention.required()
            && root.is_some_and(|r| {
                r.pending.is_empty()
                    && r.source_waits.is_empty()
                    && r.audit.as_ref().is_some_and(|audit| {
                        audit.current
                            && audit.complete
                            && audit.coverage_complete
                            && audit.unresolved_conflicts == 0
                            && audit.unconfirmed_operations == 0
                    })
            })
            && matches!(
                state.convergence,
                Convergence::Checking | Convergence::Confirmed
            )
        {
            state.convergence = Convergence::Confirmed;
        }
        Self::from_activity_samples(
            &state,
            actions.clone().map(|a| (a.kind, a.state)),
            actions
                .flat_map(|a| &a.steps)
                .chain(
                    root.into_iter()
                        .flat_map(|r| &r.unattached_steps)
                        .map(|s| &s.step),
                )
                .map(|s| (s.kind, s.state)),
        )
    }

    /// Resolve the entire card before rendering; featured selection is only a detail policy.
    pub fn resolve(view: &AccountView) -> (Option<ActivityKey>, Self) {
        let fallback = Self::from_view(view);
        let action = view
            .root
            .as_ref()
            .filter(|r| r.account == view.account)
            .into_iter()
            .flat_map(|r| r.featured.iter().chain(r.actions.iter()))
            .find(|a| {
                a.account == view.account
                    && matches!(
                        view.state.lifecycle,
                        Lifecycle::Starting | Lifecycle::Active
                    )
                    && !view.state.attention.has_problem()
                    && is_file_operation(a.kind)
                    && !matches!(a.state, ActivityState::Finished(_))
                    && (a.state == ActivityState::Running
                        || a.steps.iter().any(|s| s.state == ActivityState::Running)
                        || a.steps.iter().any(|s| {
                            s.kind == StepKind::Transfer
                                && !matches!(s.state, ActivityState::Finished(_))
                        }))
            });
        action.map_or((None, fallback), |a| (Some(a.id), Self::from_action(a)))
    }

    fn from_activity_samples(
        state: &State,
        mut actions: impl Iterator<Item = (ActionKind, ActivityState)>,
        mut steps: impl Iterator<Item = (StepKind, ActivityState)>,
    ) -> Self {
        let actions: Vec<_> = actions.by_ref().collect();
        let steps: Vec<_> = steps.by_ref().collect();
        let operating = actions
            .iter()
            .any(|(k, s)| *s == ActivityState::Running && is_file_operation(*k));
        let working = steps.iter().any(|(k, s)| {
            *s == ActivityState::Running
                && matches!(k, StepKind::Transfer | StepKind::Apply | StepKind::RollBack)
        });
        let waiting = actions
            .iter()
            .any(|(k, s)| is_file_operation(*k) && matches!(s, ActivityState::Waiting(_)))
            || steps.iter().any(|(k, s)| {
                matches!(k, StepKind::Transfer | StepKind::Apply | StepKind::RollBack)
                    && matches!(s, ActivityState::Waiting(_))
            });
        let mut resolved = state.clone();
        resolved.summary = match state.lifecycle {
            Lifecycle::NotStarted => Summary::NotStarted,
            Lifecycle::Starting => Summary::Starting,
            Lifecycle::Stopping => Summary::Stopping,
            Lifecycle::Closed => Summary::Stopped,
            Lifecycle::Active => {
                if state.attention.has_problem() {
                    Summary::NeedsAttention
                } else if operating || working {
                    Summary::Synchronizing
                } else if state.available
                    && !waiting
                    && !state.attention.required()
                    && state.convergence == Convergence::Confirmed
                {
                    Summary::Synchronized
                } else if state.attention.required()
                    || waiting
                    || state.convergence == Convergence::Pending
                {
                    Summary::Waiting
                } else {
                    Summary::Checking
                }
            }
        };
        Self::from_state(&resolved)
    }

    pub fn from_state(state: &State) -> Self {
        let (icon, subtitle, active) = match state.summary {
            Summary::NotStarted => ("view-refresh-symbolic", "Waiting for initialization", false),
            Summary::Starting => (
                "view-refresh-symbolic",
                "Initializing account resources",
                true,
            ),
            Summary::Synchronizing => ("view-refresh-symbolic", "Processing file changes", true),
            Summary::Checking => (
                "view-refresh-symbolic",
                "Analyzing local and remote files",
                true,
            ),
            Summary::Waiting => ("content-loading-symbolic", "Waiting for new changes", false),
            Summary::NeedsAttention => (
                "dialog-warning-symbolic",
                "There are pending synchronization issues",
                false,
            ),
            Summary::Synchronized => ("object-select-symbolic", "Your files are up to date", false),
            Summary::Unverified => (
                "dialog-question-symbolic",
                "Waiting for synchronization confirmation",
                false,
            ),
            Summary::Stopping => (
                "process-stop-symbolic",
                "Finishing account activities",
                true,
            ),
            Summary::Stopped => (
                "process-stop-symbolic",
                "Synchronization is not running",
                false,
            ),
            Summary::Unavailable => (
                "content-loading-symbolic",
                "Synchronization status is unavailable",
                false,
            ),
        };
        Self {
            icon,
            title: if state.summary == Summary::Synchronizing {
                gettext("Applying changes")
            } else if state.summary == Summary::Unavailable {
                gettext("Synchronization status unavailable")
            } else {
                labels::summary(state.summary)
            },
            item: gettext(subtitle),
            progress: CardMeasurement {
                text: gettext(match state.summary {
                    Summary::NotStarted => "Waiting for initialization",
                    Summary::Waiting => "Watching for new changes",
                    Summary::NeedsAttention => "Review synchronization problems",
                    Summary::Synchronized => "Waiting for new changes",
                    Summary::Unverified => "Waiting for verification",
                    Summary::Stopped => "Waiting to resume",
                    Summary::Unavailable => "Waiting for synchronization information",
                    _ => "Collecting information",
                }),
                fraction: (state.summary == Summary::Synchronized).then_some(1.0),
                inactive: !active,
                ..Default::default()
            },
        }
    }
    pub fn from_action(a: &Action) -> Self {
        let transfer = matches!(a.kind, ActionKind::Download | ActionKind::Upload);
        // Search all related steps: selection of another simultaneous span is not a phase change.
        let live = a.steps.iter().find_map(|step| {
            active_transfer_measurement(
                a.kind,
                step.kind,
                step.state,
                &step.progress,
                step.bytes_per_second,
            )
        });
        let running = a.state == ActivityState::Running;
        let mut progress = if transfer {
            if let Some(progress) = live {
                progress
            } else if let Some(last) = &a.last_transfer {
                measurement(a.kind, &last.step.progress, None, false)
            } else {
                CardMeasurement::default()
            }
        } else {
            let progress = std::iter::once(&a.progress)
                .chain(a.steps.iter().map(|step| &step.progress))
                .find(|progress| {
                    progress
                        .primary
                        .into_iter()
                        .chain(progress.quantities.iter().copied())
                        .any(|q| functional_unit(a.kind, q.unit))
                })
                .unwrap_or(&a.progress);
            measurement(a.kind, progress, None, running)
        };
        // Observation counters belong to the secondary activities, not the global card.
        if !transfer && progress.fraction.is_none() {
            progress.text.clear();
            progress.secondary.clear();
        }
        if progress.text.is_empty() {
            progress.text = gettext("Collecting information");
        }
        Self {
            icon: icon(a.kind),
            title: match a.kind {
                ActionKind::CheckLocal => gettext("Checking local files"),
                ActionKind::CheckRemote => gettext("Checking remote files"),
                ActionKind::Verify => gettext("Verifying synchronization"),
                _ => labels::action(a.kind),
            },
            item: {
                let broad = matches!(
                    a.kind,
                    ActionKind::Prepare
                        | ActionKind::CheckLocal
                        | ActionKind::CheckRemote
                        | ActionKind::Analyze
                        | ActionKind::Recover
                        | ActionKind::Verify
                        | ActionKind::UpdateInformation
                        | ActionKind::ReadInformation
                );
                let item = if broad {
                    String::new()
                } else {
                    name(a.item.as_ref())
                };
                if item.is_empty() {
                    description(a.kind)
                } else {
                    item
                }
            },
            progress,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn progress(unit: Unit, processed: u64, total: Option<u64>) -> Progress {
        Progress {
            coverage: Coverage::Partial,
            primary: Some(Quantity {
                unit,
                processed,
                total,
            }),
            quantities: vec![],
        }
    }

    #[test]
    fn transfer_waiting_for_response_keeps_known_byte_progress() {
        for (action, unit) in [
            (ActionKind::Download, Unit::BytesReceived),
            (ActionKind::Upload, Unit::BytesSubmitted),
        ] {
            let p = progress(unit, 44_100_000, Some(75_000_000));
            for reason in [
                WaitReason::Response,
                WaitReason::Provider,
                WaitReason::LocalIo,
            ] {
                let waiting = active_transfer_measurement(
                    action,
                    StepKind::Transfer,
                    ActivityState::Waiting(reason),
                    &p,
                    Some(1000),
                )
                .unwrap();
                assert_eq!(waiting.fraction, Some(0.588));
                assert!(!waiting.text.is_empty());
                assert!(!waiting.text.contains("/s"));
            }
            for outcome in [Outcome::Completed, Outcome::Failed, Outcome::Interrupted] {
                assert!(active_transfer_measurement(
                    action,
                    StepKind::Transfer,
                    ActivityState::Finished(outcome),
                    &p,
                    None
                )
                .is_none());
            }
            assert!(active_transfer_measurement(
                action,
                StepKind::Hash,
                ActivityState::Running,
                &p,
                None
            )
            .is_none());
            assert!(active_transfer_measurement(
                action,
                StepKind::Transfer,
                ActivityState::Waiting(WaitReason::Response),
                &progress(unit, 10, None),
                None
            )
            .unwrap()
            .fraction
            .is_none());
        }
    }

    #[test]
    fn every_operation_has_a_functional_representation() {
        for kind in [
            ActionKind::Prepare,
            ActionKind::Download,
            ActionKind::Upload,
            ActionKind::CheckLocal,
            ActionKind::CheckRemote,
            ActionKind::Analyze,
            ActionKind::CreateFolder,
            ActionKind::Move,
            ActionKind::Rename,
            ActionKind::Trash,
            ActionKind::ProjectShortcut,
            ActionKind::Recover,
            ActionKind::RecordConflict,
            ActionKind::UpdateInformation,
            ActionKind::Verify,
            ActionKind::ReadInformation,
        ] {
            assert!(!icon(kind).is_empty());
            assert!(!description(kind).is_empty());
            assert!(!labels::action(kind).is_empty());
            let internal = measurement(
                kind,
                &progress(Unit::BytesHashed, 50, Some(100)),
                None,
                true,
            );
            assert!(internal.text.is_empty());
            assert!(internal.fraction.is_none());
        }
    }

    #[test]
    fn transfers_measure_only_actual_bytes_and_keep_completed_quantities() {
        for (kind, unit) in [
            (ActionKind::Download, Unit::BytesReceived),
            (ActionKind::Upload, Unit::BytesSubmittedThisAttempt),
        ] {
            let unknown = measurement(kind, &progress(unit, 20, None), Some(10), true);
            assert!(unknown.fraction.is_none());
            assert!(!unknown.text.is_empty());
            assert!(!unknown.text.contains("/s"));
            assert!(unknown.secondary.contains("/s"));
            assert!(!unknown.secondary.contains('%'));
            let initial = measurement(kind, &progress(unit, 0, Some(100)), None, true);
            assert_eq!(initial.fraction, Some(0.0));
            let active = measurement(kind, &progress(unit, 20, Some(100)), Some(10), true);
            assert_eq!(active.fraction, Some(0.2));
            assert!(active.secondary.contains("20%"));
            assert!(!active.text.contains('%'));
            let complete = measurement(kind, &progress(unit, 100, Some(100)), None, false);
            assert!(complete.fraction.is_none());
            assert!(complete.secondary.contains("100%"));
            assert!(!complete.text.contains("/s"));
            for total in [Some(0), Some(10)] {
                assert!(measurement(kind, &progress(unit, 20, total), None, true)
                    .fraction
                    .is_none());
            }
        }
    }

    #[test]
    fn functional_counters_ignore_internal_measurements_and_waits() {
        for (kind, unit) in [
            (ActionKind::CheckLocal, Unit::EntriesCompleted),
            (ActionKind::CheckRemote, Unit::ItemsCollected),
            (ActionKind::Analyze, Unit::Analyses),
            (ActionKind::Recover, Unit::RecoveryRecords),
            (ActionKind::Verify, Unit::ItemsChecked),
        ] {
            let p = progress(unit, 3, Some(10));
            assert_eq!(measurement(kind, &p, None, true).fraction, Some(0.3));
            assert!(measurement(kind, &p, None, false).fraction.is_none());
            assert!(
                measurement(kind, &progress(Unit::Records, 3, Some(10)), None, true)
                    .text
                    .is_empty()
            );
        }
    }
}

/// Continuity includes the account as well as the opaque process-local activity key.
pub(super) struct CardState<K> {
    current: Option<(K, CardText)>,
}
impl<K: PartialEq> CardState<K> {
    pub fn update(&mut self, mut next: Option<(K, CardText)>) -> Option<&CardText> {
        if let (Some((key, text)), Some((previous_key, previous))) = (&mut next, &self.current) {
            if key == previous_key {
                text.title.clone_from(&previous.title);
                text.item.clone_from(&previous.item);
                text.icon = previous.icon;
                if text.progress.fraction.is_none() && previous.progress.fraction.is_some() {
                    text.progress.fraction = previous.progress.fraction;
                    if text.progress.text.is_empty()
                        || text.progress.text == gettext("Collecting information")
                    {
                        text.progress.text.clone_from(&previous.progress.text);
                    }
                    // A retained measurement does not imply an ongoing transfer speed.
                    if text.progress.secondary.is_empty() {
                        text.progress.secondary = gettext("{percent}%").replace(
                            "{percent}",
                            &number(
                                (previous.progress.fraction.unwrap_or(0.0) * 100.0).round() as u64
                            ),
                        );
                    }
                }
            }
        }
        self.current = next;
        self.current.as_ref().map(|(_, text)| text)
    }
}

impl<K> Default for CardState<K> {
    fn default() -> Self {
        Self { current: None }
    }
}

#[cfg(test)]
mod continuity_tests {
    use super::*;
    fn text(item: &str, fraction: Option<f64>) -> CardText {
        CardText {
            icon: "go-down-symbolic",
            title: "Downloading file".into(),
            item: item.into(),
            progress: CardMeasurement {
                text: "64 bytes".into(),
                fraction,
                ..Default::default()
            },
        }
    }
    #[test]
    fn substeps_preserve_identity_while_progress_changes() {
        let mut state = CardState::default();
        for fraction in [None, Some(0.2), Some(0.8)] {
            let current = state
                .update(Some((("account", 1), text("Video.mp4", fraction))))
                .unwrap();
            assert_eq!(current.item, "Video.mp4");
            assert_eq!(current.progress.fraction, fraction);
        }
        let current = state
            .update(Some((
                ("account", 1),
                text("internal temporary file", None),
            )))
            .unwrap();
        assert_eq!(current.item, "Video.mp4");
        assert_eq!(current.title, "Downloading file");
        assert_eq!(current.progress.fraction, Some(0.8));
        assert!(!current.progress.secondary.contains("/s"));
    }
    #[test]
    fn featured_changes_account_switches_and_idle_clear_previous_identity() {
        let mut state = CardState::default();
        state.update(Some((("first", 1), text("one", Some(0.5)))));
        assert_eq!(
            state
                .update(Some((("first", 2), text("two", None))))
                .unwrap()
                .item,
            "two"
        );
        assert_eq!(
            state
                .update(Some((("second", 2), text("three", None))))
                .unwrap()
                .item,
            "three"
        );
        assert!(state.update(None).is_none());
        assert_eq!(
            state
                .update(Some((("second", 2), text("new", None))))
                .unwrap()
                .item,
            "new"
        );
    }
}

#[cfg(test)]
mod activity_fallback_tests {
    use super::*;

    fn state() -> State {
        State {
            functional: Functional::Unavailable,
            lifecycle: Lifecycle::Active,
            operational: Operational::Working,
            convergence: Convergence::CannotConfirm,
            available: false,
            attention: Attention::default(),
            summary: Summary::Unavailable,
        }
    }

    fn resolve(
        state: &State,
        actions: &[(ActionKind, ActivityState)],
        steps: &[(StepKind, ActivityState)],
    ) -> CardText {
        CardText::from_activity_samples(state, actions.iter().copied(), steps.iter().copied())
    }

    fn assert_checking(text: &CardText) {
        assert_eq!(text.icon, "view-refresh-symbolic");
        assert_eq!(text.title, gettext("Checking for changes"));
        assert_eq!(text.item, gettext("Analyzing local and remote files"));
        assert_eq!(text.progress.text, gettext("Collecting information"));
        assert!(!text.progress.inactive);
        assert!(text.progress.fraction.is_none());
    }

    #[test]
    fn known_checks_without_a_featured_transfer_override_unavailable_confirmation() {
        for kind in [
            ActionKind::CheckLocal,
            ActionKind::CheckRemote,
            ActionKind::Analyze,
            ActionKind::Verify,
        ] {
            assert_checking(&resolve(&state(), &[(kind, ActivityState::Running)], &[]));
        }
        // These samples cover both attached child spans and spans with a missing parent.
        for kind in [
            StepKind::ReadLocal,
            StepKind::ReadRemote,
            StepKind::ReadChanges,
            StepKind::Analyze,
            StepKind::Compare,
            StepKind::VerifyIntegrity,
            StepKind::Confirm,
        ] {
            assert_checking(&resolve(&state(), &[], &[(kind, ActivityState::Running)]));
        }
        for summary in [Summary::Checking, Summary::Waiting, Summary::Unverified] {
            let mut state = state();
            state.summary = summary;
            assert_checking(&resolve(
                &state,
                &[(ActionKind::Analyze, ActivityState::Running)],
                &[],
            ));
        }
    }

    #[test]
    fn monitoring_cycles_preserve_all_confirmed_visual_elements() {
        use std::{sync::Arc, time::Instant};
        let mut state = state();
        state.available = true;
        state.functional = Functional::Synchronizing;
        state.convergence = Convergence::Checking;
        let account = drivesync_engine::AccountId("account".into());
        let mut root = RootView {
            updated: Instant::now(),
            audit_in_progress: false,
            root: drivesync_engine::models::SyncRootId("root".into()),
            account: account.clone(),
            session: 1,
            revision: 1,
            state: state.clone(),
            actions: vec![],
            featured: None,
            progress: super::tests::progress(Unit::Analyses, 0, None),
            pending: vec![],
            source_waits: vec![],
            unattached_steps: vec![],
            recent: vec![],
            audit: Some(AuditHorizon {
                current: true,
                epoch: 1,
                capture_revision: 1,
                checked: Instant::now(),
                complete: true,
                coverage_complete: true,
                converged_items: 10,
                inventory_items: 10,
                unresolved_conflicts: 0,
                unconfirmed_operations: 0,
            }),
        };
        let sample = |root: &RootView| AccountView {
            account: account.clone(),
            revision: root.revision,
            state: state.clone(),
            root: Some(Arc::new(root.clone())),
        };
        let expected = CardText::resolve(&sample(&root)).1;
        assert_eq!(expected.title, gettext("Synchronized"));
        for _ in 0..3 {
            for auditing in [false, true, false] {
                root.audit_in_progress = auditing;
                root.revision += 1;
                let actual = CardText::resolve(&sample(&root)).1;
                assert_eq!(actual.title, expected.title);
                assert_eq!(actual.icon, expected.icon);
                assert_eq!(actual.item, expected.item);
                assert_eq!(actual.progress.text, expected.progress.text);
                assert_eq!(actual.progress.secondary, expected.progress.secondary);
                assert_eq!(actual.progress.fraction, expected.progress.fraction);
                assert_eq!(actual.progress.inactive, expected.progress.inactive);
            }
        }
        for kind in [
            ActionKind::CheckLocal,
            ActionKind::CheckRemote,
            ActionKind::Analyze,
            ActionKind::Verify,
            ActionKind::ReadInformation,
            ActionKind::UpdateInformation,
        ] {
            for status in [
                ActivityState::Running,
                ActivityState::Waiting(WaitReason::NextObservation),
            ] {
                let mut confirmed = state.clone();
                confirmed.convergence = Convergence::Confirmed;
                let actual = resolve(&confirmed, &[(kind, status)], &[]);
                assert_eq!(actual.title, expected.title);
                assert_eq!(actual.progress.fraction, Some(1.0));
                assert!(actual.progress.inactive);
            }
        }
        for kind in [
            StepKind::ReadLocal,
            StepKind::ReadRemote,
            StepKind::ReadChanges,
            StepKind::Analyze,
            StepKind::Compare,
            StepKind::VerifyIntegrity,
            StepKind::Confirm,
            StepKind::Persist,
            StepKind::UpdateStatus,
        ] {
            let mut confirmed = state.clone();
            confirmed.convergence = Convergence::Confirmed;
            let actual = resolve(&confirmed, &[], &[(kind, ActivityState::Running)]);
            assert_eq!(actual.title, expected.title);
            assert_eq!(actual.icon, expected.icon);
            assert_eq!(actual.item, expected.item);
            assert_eq!(actual.progress.text, expected.progress.text);
            assert_eq!(actual.progress.fraction, expected.progress.fraction);
            assert!(actual.progress.inactive);
        }
        let mut pending = sample(&root);
        pending.state.convergence = Convergence::Pending;
        assert_eq!(
            CardText::resolve(&pending).1.title,
            labels::summary(Summary::Waiting)
        );
        root.audit.as_mut().unwrap().current = false;
        assert_checking(&CardText::resolve(&sample(&root)).1);
        root.audit.as_mut().unwrap().current = true;
        root.audit.as_mut().unwrap().complete = false;
        assert_checking(&CardText::resolve(&sample(&root)).1);
        root.audit = None;
        assert_checking(&CardText::resolve(&sample(&root)).1);
    }

    #[test]
    fn concrete_work_and_pending_effects_supersede_confirmation() {
        let mut s = state();
        s.available = true;
        s.convergence = Convergence::Confirmed;
        for kind in [ActionKind::Download, ActionKind::Upload, ActionKind::Move] {
            assert_eq!(
                resolve(&s, &[(kind, ActivityState::Running)], &[]).title,
                gettext("Applying changes")
            );
        }
        for kind in [StepKind::Transfer, StepKind::Apply] {
            assert_eq!(
                resolve(&s, &[], &[(kind, ActivityState::Running)]).title,
                gettext("Applying changes")
            );
        }
        assert_eq!(
            resolve(
                &s,
                &[(
                    ActionKind::Upload,
                    ActivityState::Waiting(WaitReason::Queue)
                )],
                &[]
            )
            .title,
            labels::summary(Summary::Waiting)
        );
        s.attention.pending = 1;
        assert_eq!(
            resolve(&s, &[], &[]).title,
            labels::summary(Summary::Waiting)
        );
        s.attention.pending = 0;
        s.attention.unconfirmed_effects = true;
        assert_eq!(
            resolve(&s, &[], &[]).title,
            labels::summary(Summary::Waiting)
        );
    }

    #[test]
    fn account_scope_queues_and_historical_counters_are_independent() {
        use std::{sync::Arc, time::Instant};
        let mut state = state();
        state.operational = Operational::Idle;
        let account = drivesync_engine::AccountId("first".into());
        let mut root = RootView {
            updated: Instant::now(),
            audit_in_progress: true,
            root: drivesync_engine::models::SyncRootId("root".into()),
            account: account.clone(),
            session: 1,
            revision: 1,
            state: state.clone(),
            actions: vec![],
            featured: None,
            progress: super::tests::progress(Unit::Analyses, 9999, None),
            pending: vec![],
            source_waits: vec![],
            unattached_steps: vec![],
            recent: vec![],
            audit: None,
        };
        let mut view = AccountView {
            account,
            revision: 1,
            state,
            root: Some(Arc::new(root.clone())),
        };
        assert_checking(&CardText::resolve(&view).1);
        view.account = drivesync_engine::AccountId("second".into());
        assert!(CardText::resolve(&view).1.progress.inactive);
        view.account = root.account.clone();
        root.audit_in_progress = false;
        view.root = Some(Arc::new(root.clone()));
        assert_eq!(
            CardText::resolve(&view).1.title,
            labels::summary(Summary::Checking)
        );
        root.source_waits
            .push(drivesync_engine::SynchronizationWait::FreshObservations);
        view.root = Some(Arc::new(root));
        assert_eq!(
            CardText::resolve(&view).1.title,
            labels::summary(Summary::Waiting)
        );
        view.root = None;
        view.state.lifecycle = Lifecycle::Starting;
        assert_eq!(
            CardText::resolve(&view).1.title,
            labels::summary(Summary::Starting)
        );
    }

    #[test]
    fn waits_idle_and_partial_information_are_not_unavailability() {
        let mut s = state();
        s.operational = Operational::Idle;
        let idle = resolve(&s, &[], &[]);
        assert_eq!(idle.title, labels::summary(Summary::Checking));
        assert!(!idle.progress.inactive);
        for status in [
            ActivityState::Waiting(WaitReason::Queue),
            ActivityState::Waiting(WaitReason::NextObservation),
            ActivityState::Waiting(WaitReason::Provider),
        ] {
            let text = resolve(&s, &[(ActionKind::CheckLocal, status)], &[]);
            assert_checking(&text);
        }
        for outcome in [Outcome::Completed, Outcome::Failed] {
            assert_eq!(
                resolve(
                    &s,
                    &[(ActionKind::Analyze, ActivityState::Finished(outcome))],
                    &[]
                )
                .title,
                idle.title
            );
        }
        assert!(
            !resolve(&s, &[], &[(StepKind::Hash, ActivityState::Running)])
                .progress
                .inactive
        );
    }

    #[test]
    fn lifecycle_attention_and_current_confirmation_have_precedence() {
        let mut s = state();
        for (lifecycle, summary) in [
            (Lifecycle::NotStarted, Summary::NotStarted),
            (Lifecycle::Starting, Summary::Starting),
            (Lifecycle::Stopping, Summary::Stopping),
            (Lifecycle::Closed, Summary::Stopped),
        ] {
            s.lifecycle = lifecycle;
            assert_eq!(
                resolve(&s, &[(ActionKind::Analyze, ActivityState::Running)], &[]).title,
                labels::summary(summary)
            );
        }
        s.lifecycle = Lifecycle::Active;
        s.attention.failures = 1;
        assert_eq!(
            resolve(&s, &[], &[]).title,
            labels::summary(Summary::NeedsAttention)
        );
        s.attention.failures = 0;
        s.available = true;
        s.convergence = Convergence::Confirmed;
        assert_eq!(
            resolve(&s, &[(ActionKind::Analyze, ActivityState::Running)], &[])
                .progress
                .fraction,
            Some(1.0)
        );
        s.convergence = Convergence::Stale;
        s.operational = Operational::Idle;
        assert!(resolve(&s, &[], &[]).progress.fraction.is_none());
    }
}
