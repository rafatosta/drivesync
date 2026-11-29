//! Functional presentation for the selected account card, independent of activity rows.
use super::{labels, presentation::*};
use drivesync_engine::sync_view::*;
use gettextrs::gettext;

pub(super) struct CardText {
    pub icon: &'static str,
    pub title: String,
    pub item: String,
    pub progress: Measurement,
}

fn icon(kind: ActionKind) -> &'static str {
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
        _ => "folder-sync-symbolic",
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
) -> Measurement {
    let primary = progress
        .primary
        .into_iter()
        .chain(progress.quantities.iter().copied())
        .find(|q| functional_unit(kind, q.unit));
    let mut value = Measurement::from_progress(
        &Progress {
            coverage: progress.coverage,
            primary,
            quantities: vec![],
        },
        speed.filter(|_| running && primary.is_some_and(|q| q.processed > 0)),
    );
    if let Some(fraction) = value.fraction {
        value.text.push_str(&format!(" · {:.0}%", fraction * 100.0));
    }
    if !running
        || matches!(kind, ActionKind::Download | ActionKind::Upload)
            && primary.is_some_and(|q| q.processed == 0)
    {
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
) -> Option<Measurement> {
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
        let progress = if transfer {
            if let Some(progress) = live {
                progress
            } else if let Some(last) = &a.last_transfer {
                measurement(a.kind, &last.step.progress, None, false)
            } else {
                Measurement::default()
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
        Self {
            icon: icon(a.kind),
            title: match a.kind {
                ActionKind::CheckLocal => gettext("Checking local files"),
                ActionKind::CheckRemote => gettext("Checking remote files"),
                ActionKind::Verify => gettext("Verifying synchronization"),
                _ => labels::action(a.kind),
            },
            item: if matches!(a.kind, ActionKind::Prepare | ActionKind::Verify) {
                String::new()
            } else {
                name(a.item.as_ref())
            },
            progress,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn progress(unit: Unit, processed: u64, total: Option<u64>) -> Progress {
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
            let active = measurement(kind, &progress(unit, 20, Some(100)), Some(10), true);
            assert_eq!(active.fraction, Some(0.2));
            let complete = measurement(kind, &progress(unit, 100, Some(100)), None, false);
            assert!(complete.fraction.is_none());
            assert!(complete.text.contains("100%"));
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
            progress: Measurement {
                text: "64 bytes".into(),
                fraction,
            },
        }
    }
    #[test]
    fn substeps_preserve_identity_while_progress_changes() {
        let mut state = CardState::default();
        for fraction in [None, Some(0.2), Some(0.8), None, None] {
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
