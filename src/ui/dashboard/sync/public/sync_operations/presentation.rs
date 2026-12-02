//! Adapt immutable Engine snapshots to independent operation presentations.
use super::super::{
    labels,
    presentation::{name, number, quantity},
};
use drivesync_engine::{sync_view::*, Account, AccountId};
use gettextrs::gettext;
use std::collections::HashSet;

#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct OperationId(pub AccountId, pub ActivityKey);

#[derive(Clone, PartialEq)]
pub(crate) struct OperationData {
    pub item: String,
    pub description: String,
    pub icon: &'static str,
    pub fraction: Option<f64>,
    pub measurement: String,
    pub percent: String,
    pub transfer_active: bool,
    pub speed: String,
    pub detail: String,
    /// Current work shows progress; a published result only shows its outcome.
    pub active: bool,
}

#[derive(Clone, PartialEq)]
pub(crate) struct Operation {
    pub id: OperationId,
    pub data: OperationData,
}

fn is_operation(kind: ActionKind) -> bool {
    matches!(
        kind,
        ActionKind::Download
            | ActionKind::Upload
            | ActionKind::Rename
            | ActionKind::Move
            | ActionKind::Trash
            | ActionKind::CreateFolder
            | ActionKind::ProjectShortcut
    )
}

fn icon(kind: ActionKind) -> &'static str {
    match kind {
        ActionKind::Download => "folder-download-symbolic",
        ActionKind::Upload => "document-send-symbolic",
        ActionKind::Rename => "document-edit-symbolic",
        ActionKind::Move => "folder-symbolic",
        ActionKind::Trash => "user-trash-symbolic",
        ActionKind::CreateFolder => "folder-new-symbolic",
        ActionKind::ProjectShortcut => "insert-link-symbolic",
        _ => "view-refresh-symbolic",
    }
}

fn stage(kind: StepKind) -> String {
    gettext(match kind {
        StepKind::Hash => "Hashing file",
        StepKind::VerifyIntegrity => "Verifying integrity",
        StepKind::Apply => "Applying change",
        StepKind::Publish => "Publishing",
        StepKind::Persist => "Saving information",
        StepKind::Confirm | StepKind::AwaitConfirmation => "Confirming change",
        StepKind::Transfer => "Transferring file",
        _ => "Collecting information",
    })
}

fn transfer_quantity(kind: ActionKind, progress: &Progress) -> Option<Quantity> {
    progress
        .primary
        .into_iter()
        .chain(progress.quantities.iter().copied())
        .filter(|q| match kind {
            ActionKind::Download => q.unit == Unit::BytesReceived,
            ActionKind::Upload => matches!(
                q.unit,
                Unit::BytesSubmitted | Unit::BytesSubmittedThisAttempt
            ),
            _ => false,
        })
        .min_by_key(|q| {
            !q.total
                .is_some_and(|total| total > 0 && q.processed <= total)
        })
}

fn fraction(q: Quantity) -> Option<f64> {
    q.total
        .filter(|&total| total > 0 && q.processed <= total)
        .map(|total| q.processed as f64 / total as f64)
}

fn relevant(
    kind: ActionKind,
    state: ActivityState,
    steps: impl Iterator<Item = (StepKind, ActivityState)>,
) -> bool {
    is_operation(kind)
        && !matches!(state, ActivityState::Finished(_))
        && (state == ActivityState::Running
            || steps.into_iter().any(|(kind, state)| {
                state == ActivityState::Running
                    || (kind == StepKind::Transfer && !matches!(state, ActivityState::Finished(_)))
            }))
}

fn description(kind: ActionKind, account_name: Option<&str>) -> String {
    let title = labels::action(kind);
    account_name.map_or_else(|| title.clone(), |account| format!("{title} · {account}"))
}

fn transfer_measurement(
    kind: ActionKind,
    active: Option<(&Progress, ActivityState, Option<u64>)>,
    last: Option<&Progress>,
) -> (Option<f64>, String, String) {
    let active_quantity = active.and_then(|(progress, _, _)| transfer_quantity(kind, progress));
    let last_quantity = last.and_then(|progress| transfer_quantity(kind, progress));
    let fraction = active_quantity.and_then(fraction);
    let measurement = active_quantity
        .or_else(|| active.is_none().then_some(last_quantity).flatten())
        .map(|mut q| {
            q.total = q.total.filter(|&total| total > 0 && q.processed <= total);
            quantity(q)
        })
        .unwrap_or_default();
    let speed = active
        .filter(|(_, state, _)| *state == ActivityState::Running)
        .filter(|_| active_quantity.is_some_and(|q| q.processed > 0))
        .and_then(|(_, _, speed)| speed)
        .map(|speed| gettext("{size}/s").replace("{size}", &gtk::glib::format_size(speed)))
        .unwrap_or_default();
    (fraction, measurement, speed)
}

fn from_action(action: &Action, account_name: Option<&str>) -> Operation {
    let transfer = action
        .steps
        .iter()
        .filter(|_| matches!(action.kind, ActionKind::Download | ActionKind::Upload))
        .find(|step| {
            step.kind == StepKind::Transfer && !matches!(step.state, ActivityState::Finished(_))
        });
    let current = transfer.or_else(|| {
        action
            .steps
            .iter()
            .find(|step| !matches!(step.state, ActivityState::Finished(_)))
    });
    let (fraction, measurement, speed) = transfer_measurement(
        action.kind,
        transfer.map(|step| (&step.progress, step.state, step.bytes_per_second)),
        action
            .last_transfer
            .as_ref()
            .map(|last| &last.step.progress),
    );
    let item = name(action.item.as_ref());
    let percent = fraction
        .map(|value| {
            gettext("{percent}%").replace("{percent}", &number((value * 100.0).round() as u64))
        })
        .unwrap_or_default();
    Operation {
        id: OperationId(action.account.clone(), action.id),
        data: OperationData {
            item,
            description: description(action.kind, account_name),
            icon: icon(action.kind),
            fraction,
            measurement,
            percent,
            transfer_active: transfer.is_some(),
            speed,
            detail: current.map_or_else(
                || gettext("Collecting information"),
                |step| stage(step.kind),
            ),
            active: true,
        },
    }
}

fn from_result(
    account: &AccountId,
    result: &ActionResult,
    account_name: Option<&str>,
) -> Operation {
    Operation {
        id: OperationId(account.clone(), result.id),
        data: OperationData {
            item: name(result.item.as_ref()),
            description: description(result.kind, account_name),
            icon: icon(result.kind),
            fraction: None,
            measurement: String::new(),
            percent: String::new(),
            transfer_active: false,
            speed: String::new(),
            detail: labels::outcome(result.outcome),
            active: false,
        },
    }
}

/// Only actions in the selected account's root are eligible; nested steps never become rows.
pub(crate) fn account(view: &AccountView, account_name: Option<&str>) -> Vec<Operation> {
    let Some(root) = view
        .root
        .as_ref()
        .filter(|root| root.account == view.account)
    else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut operations: Vec<_> = root
        .actions
        .iter()
        .chain(root.featured.iter())
        .filter(|action| {
            action.account == view.account
                && action.root == root.root
                && action.session == root.session
                && relevant(
                    action.kind,
                    action.state,
                    action.steps.iter().map(|step| (step.kind, step.state)),
                )
                && seen.insert(action.id)
        })
        .map(|action| from_action(action, account_name))
        .collect();
    // The Engine already bounds and deduplicates results; active work keeps precedence.
    operations.extend(
        root.recent
            .iter()
            .filter(|result| is_operation(result.kind) && seen.insert(result.id))
            .map(|result| from_result(&view.account, result, account_name)),
    );
    operations
}

pub(crate) fn global(view: &EngineView, roster: &[Account]) -> Vec<Operation> {
    view.accounts
        .iter()
        .filter(|(id, account_view)| *id == &account_view.account)
        .flat_map(|(_, account_view)| {
            let id = &account_view.account;
            let display = roster
                .iter()
                .find(|account| &account.id == id)
                .map(|account| {
                    account
                        .display_name
                        .as_deref()
                        .filter(|s| !s.trim().is_empty())
                        .or(account.email.as_deref().filter(|s| !s.trim().is_empty()))
                        .unwrap_or(&account.provider_user_id)
                })
                .unwrap_or(&id.0);
            account(account_view, Some(display))
        })
        .collect()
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
    fn only_file_effects_are_relevant_and_terminal_results_are_not_work() {
        for kind in [
            ActionKind::Download,
            ActionKind::Upload,
            ActionKind::Rename,
            ActionKind::Move,
            ActionKind::Trash,
            ActionKind::CreateFolder,
            ActionKind::ProjectShortcut,
        ] {
            assert!(relevant(kind, ActivityState::Running, [].into_iter()));
            assert!(!relevant(
                kind,
                ActivityState::Finished(Outcome::Completed),
                [(StepKind::Transfer, ActivityState::Running)].into_iter()
            ));
            assert!(relevant(
                kind,
                ActivityState::Waiting(WaitReason::Response),
                [(
                    StepKind::Transfer,
                    ActivityState::Waiting(WaitReason::Response)
                )]
                .into_iter()
            ));
        }
        for kind in [
            ActionKind::CheckLocal,
            ActionKind::CheckRemote,
            ActionKind::Analyze,
            ActionKind::Verify,
            ActionKind::Recover,
            ActionKind::RecordConflict,
            ActionKind::UpdateInformation,
            ActionKind::ReadInformation,
        ] {
            assert!(!relevant(kind, ActivityState::Running, [].into_iter()));
        }
        assert!(!relevant(
            ActionKind::Upload,
            ActivityState::Waiting(WaitReason::Queue),
            [].into_iter()
        ));
    }

    #[test]
    fn transfer_progress_uses_only_compatible_valid_quantities() {
        for (kind, unit) in [
            (ActionKind::Download, Unit::BytesReceived),
            (ActionKind::Upload, Unit::BytesSubmitted),
            (ActionKind::Upload, Unit::BytesSubmittedThisAttempt),
        ] {
            let q = transfer_quantity(kind, &progress(unit, 20, Some(100))).unwrap();
            assert_eq!(fraction(q), Some(0.2));
            assert_eq!(
                fraction(transfer_quantity(kind, &progress(unit, 0, Some(100))).unwrap()),
                Some(0.0)
            );
            for total in [None, Some(0), Some(10)] {
                assert_eq!(
                    fraction(transfer_quantity(kind, &progress(unit, 20, total)).unwrap()),
                    None
                );
            }
            assert!(transfer_quantity(kind, &progress(Unit::BytesHashed, 20, Some(100))).is_none());
        }
        assert!(transfer_quantity(
            ActionKind::Rename,
            &progress(Unit::BytesReceived, 20, Some(100))
        )
        .is_none());
    }

    #[test]
    fn transfer_phases_do_not_reuse_speed_or_fake_overall_progress() {
        for (kind, unit) in [
            (ActionKind::Download, Unit::BytesReceived),
            (ActionKind::Upload, Unit::BytesSubmitted),
        ] {
            let measured = progress(unit, 20, Some(100));
            let (fraction, text, speed) = transfer_measurement(
                kind,
                Some((&measured, ActivityState::Running, Some(1_000))),
                None,
            );
            assert_eq!(fraction, Some(0.2));
            assert!(!text.is_empty());
            assert!(speed.contains("/s"));
            let (fraction, text, speed) = transfer_measurement(
                kind,
                Some((
                    &measured,
                    ActivityState::Waiting(WaitReason::Response),
                    Some(1_000),
                )),
                None,
            );
            assert_eq!(fraction, Some(0.2));
            assert!(!text.is_empty());
            assert!(speed.is_empty());
            let (fraction, text, speed) = transfer_measurement(kind, None, Some(&measured));
            assert_eq!(fraction, None);
            assert!(!text.is_empty());
            assert!(!text.contains('%'));
            assert!(speed.is_empty());
            let unknown = progress(unit, 20, None);
            let (fraction, text, speed) = transfer_measurement(
                kind,
                Some((&unknown, ActivityState::Running, None)),
                Some(&measured),
            );
            assert_eq!(fraction, None);
            assert!(!text.is_empty());
            assert!(!text.contains('%'));
            assert!(speed.is_empty());
            let unmeasured = Progress {
                coverage: Coverage::Unavailable,
                primary: None,
                quantities: vec![],
            };
            let (_, text, _) = transfer_measurement(
                kind,
                Some((&unmeasured, ActivityState::Running, None)),
                Some(&measured),
            );
            assert!(
                text.is_empty(),
                "a new transfer cannot inherit the last transfer's bytes"
            );
        }
    }

    #[test]
    fn account_context_is_optional() {
        let title = description(ActionKind::Download, None);
        assert_eq!(title, labels::action(ActionKind::Download));
        assert_eq!(
            description(ActionKind::Download, Some("Personal")),
            format!("{title} · Personal")
        );
    }
}
