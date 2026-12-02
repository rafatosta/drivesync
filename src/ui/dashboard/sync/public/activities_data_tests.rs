use super::*;
use drivesync_engine::models::SyncRootId;
use std::sync::Arc;

fn account(id: &str, analyses: Option<u64>) -> AccountView {
    let account = AccountId(id.into());
    let state = State {
        functional: Functional::NotEstablished,
        lifecycle: Lifecycle::Active,
        operational: Operational::Idle,
        convergence: Convergence::Unverified,
        available: true,
        attention: Attention::default(),
        summary: Summary::Waiting,
    };
    let root = RootView {
        updated: Instant::now(),
        audit_in_progress: false,
        root: SyncRootId("root".into()),
        account: account.clone(),
        session: 1,
        revision: 1,
        state: state.clone(),
        actions: vec![],
        featured: None,
        progress: Progress {
            coverage: Coverage::Partial,
            primary: None,
            quantities: analyses
                .into_iter()
                .map(|value| Quantity {
                    unit: Unit::Analyses,
                    processed: value,
                    total: None,
                })
                .collect(),
        },
        pending: vec![],
        source_waits: vec![],
        unattached_steps: vec![],
        recent: vec![],
        audit: None,
    };
    AccountView {
        account,
        revision: 1,
        state,
        root: Some(Arc::new(root)),
    }
}

fn engine(views: Vec<AccountView>) -> EngineView {
    EngineView {
        revision: 1,
        state: account("state", None).state,
        accounts: views
            .into_iter()
            .map(|v| (v.account.clone(), Arc::new(v)))
            .collect(),
        active_accounts: 0,
        working_accounts: 0,
        waiting_accounts: 0,
        attention_accounts: 0,
        actions: vec![],
        featured: None,
        progress: Coverage::Unavailable,
    }
}

fn measured(unit: Unit, value: u64, status: ActivityStatus) -> ActivityData {
    ActivityData {
        count: Some(Count { unit, value }),
        partial: false,
        status,
    }
}

#[test]
fn quantities_are_independent_and_not_duplicated() {
    let p = Progress {
        coverage: Coverage::Partial,
        primary: Some(Quantity {
            unit: Unit::ItemsCollected,
            processed: 836,
            total: None,
        }),
        quantities: vec![
            Quantity {
                unit: Unit::ItemsCollected,
                processed: 836,
                total: None,
            },
            Quantity {
                unit: Unit::PagesReceived,
                processed: 101,
                total: None,
            },
            Quantity {
                unit: Unit::EntriesVisited,
                processed: 238,
                total: None,
            },
            Quantity {
                unit: Unit::Analyses,
                processed: 5236,
                total: None,
            },
        ],
    };
    assert_eq!(
        count(ActionKind::CheckLocal, &[&p]),
        Some(Count {
            unit: Unit::EntriesVisited,
            value: 238
        })
    );
    assert_eq!(
        count(ActionKind::CheckRemote, &[&p, &p]),
        Some(Count {
            unit: Unit::ItemsCollected,
            value: 836
        })
    );
    assert_eq!(
        count(ActionKind::Analyze, &[&p]),
        Some(Count {
            unit: Unit::Analyses,
            value: 5236
        })
    );
    assert_eq!(count(ActionKind::CheckRemote, &[]), None);
}

#[test]
fn transfer_reads_are_not_mistaken_for_discovery() {
    let bytes = Progress {
        coverage: Coverage::Partial,
        primary: Some(Quantity {
            unit: Unit::BytesRead,
            processed: 100,
            total: None,
        }),
        quantities: vec![],
    };
    assert!(!activity_step(
        ActionKind::CheckLocal,
        Some(ActionKind::Upload),
        &bytes
    ));
    assert!(!activity_step(ActionKind::CheckLocal, None, &bytes));
    assert!(activity_step(
        ActionKind::CheckLocal,
        Some(ActionKind::CheckLocal),
        &bytes
    ));
    let observed = Progress {
        primary: Some(Quantity {
            unit: Unit::EntriesVisited,
            processed: 42,
            total: None,
        }),
        ..bytes
    };
    assert!(activity_step(
        ActionKind::CheckLocal,
        Some(ActionKind::Upload),
        &observed
    ));
    assert!(!activity_step(
        ActionKind::Analyze,
        Some(ActionKind::CheckLocal),
        &observed
    ));
}

#[test]
fn statuses_require_completion_and_routine_wait_is_not_an_error() {
    use ActivityStatus::*;
    assert_eq!(status(ActivityState::Running, Unknown), Running);
    assert_eq!(
        status(ActivityState::Waiting(WaitReason::NextObservation), Running),
        Unknown
    );
    assert_eq!(
        status(ActivityState::Finished(Outcome::Completed), Running),
        Idle
    );
    assert_eq!(
        status(ActivityState::Waiting(WaitReason::NextObservation), Idle),
        Idle
    );
    assert_eq!(
        status(ActivityState::Finished(Outcome::Interrupted), Running),
        Interrupted
    );
    assert_eq!(
        status(ActivityState::Waiting(WaitReason::Provider), Running),
        Interrupted
    );
    assert_eq!(
        status(ActivityState::Finished(Outcome::Skipped), Running),
        Unknown
    );
}

#[test]
fn completed_analysis_counter_establishes_success_without_an_active_sample() {
    let mut tracker = ActivitiesTracker::default();
    let mut view = account("first", Some(10));
    assert_eq!(tracker.account(&view)[2].status, ActivityStatus::Idle);
    tracker.accounts.get_mut(&view.account).unwrap().data[2].status = ActivityStatus::Interrupted;
    assert_eq!(tracker.account(&view)[2].status, ActivityStatus::Unknown);
    assert_eq!(tracker.account(&view)[2].status, ActivityStatus::Unknown);
    Arc::make_mut(view.root.as_mut().unwrap())
        .progress
        .quantities[0]
        .processed = 11;
    assert_eq!(tracker.account(&view)[2].status, ActivityStatus::Idle);
}

#[test]
fn retention_is_scoped_and_transfers_do_not_imply_discovery() {
    let mut tracker = ActivitiesTracker::default();
    let mut first = account("first", Some(10));
    assert_eq!(tracker.account(&first)[2].count.unwrap().value, 10);
    let stored = tracker.accounts.get_mut(&first.account).unwrap();
    stored.data[0] = measured(Unit::EntriesVisited, 12, ActivityStatus::Idle);
    stored.data[1] = measured(Unit::ItemsCollected, 15, ActivityStatus::Running);
    Arc::make_mut(first.root.as_mut().unwrap())
        .progress
        .quantities
        .clear();
    first.state.operational = Operational::Working;
    let data = tracker.account(&first);
    assert_eq!(data[0].status, ActivityStatus::Idle);
    assert_eq!(data[1].status, ActivityStatus::Unknown);
    assert_eq!(data[1].count.unwrap().value, 15);
    assert_eq!(data[2].count.unwrap().value, 10);
    tracker.accounts.get_mut(&first.account).unwrap().data[0].status = ActivityStatus::Interrupted;
    assert_eq!(tracker.account(&first)[0].status, ActivityStatus::Unknown);
    Arc::make_mut(first.root.as_mut().unwrap()).session = 2;
    let data = tracker.account(&first);
    assert_eq!(data[0].count.unwrap().value, 12);
    assert_eq!(data[0].status, ActivityStatus::Unknown);
    assert_eq!(data[2].count.unwrap().value, 10);
    let second = account("second", None);
    assert_eq!(tracker.account(&second), [ActivityData::default(); 3]);
    assert_eq!(tracker.account(&first)[0].count, None);
    Arc::make_mut(first.root.as_mut().unwrap()).session = 3;
    assert_eq!(tracker.account(&first), [ActivityData::default(); 3]);
}

#[test]
fn global_aggregation_handles_partial_units_removal_and_isolation() {
    let a = account("a", Some(10));
    let b = account("b", Some(20));
    let mut global = ActivitiesTracker::default();
    let mut individual = ActivitiesTracker::default();
    assert_eq!(individual.account(&a)[2].count.unwrap().value, 10);
    let mut view = engine(vec![a.clone(), b.clone()]);
    let data = global.global(&view);
    assert_eq!(data[2].count.unwrap().value, 30);
    assert!(!data[2].partial);
    assert_eq!(data[2].status, ActivityStatus::Idle);
    global.accounts.get_mut(&a.account).unwrap().data[0] =
        measured(Unit::EntriesVisited, 7, ActivityStatus::Idle);
    global.accounts.get_mut(&b.account).unwrap().data[0] =
        measured(Unit::EntriesCompleted, 8, ActivityStatus::Running);
    let data = global.global(&view);
    assert!(data[0].partial);
    assert_eq!(data[0].count.unwrap().value, 7);
    assert_eq!(data[0].status, ActivityStatus::Unknown);
    view.accounts.remove(&a.account);
    assert_eq!(global.global(&view)[2].count.unwrap().value, 20);
    assert!(!global.accounts.contains_key(&a.account));
    assert_eq!(individual.account(&a)[2].count.unwrap().value, 10);
    view.accounts
        .insert(a.account.clone(), Arc::new(account("a", None)));
    let data = global.global(&view);
    assert_eq!(data[2].count.unwrap().value, 20);
    assert!(data[2].partial);
}

#[test]
fn aggregate_running_and_confirmation_are_independent_of_counts() {
    let mut a = [ActivityData::default(); 3];
    let mut b = a;
    a[0] = measured(Unit::EntriesVisited, 5, ActivityStatus::Idle);
    b[0] = measured(Unit::EntriesVisited, 9, ActivityStatus::Running);
    a[1] = measured(Unit::ItemsCollected, 3, ActivityStatus::Idle);
    b[1] = measured(Unit::ItemsCollected, 4, ActivityStatus::Idle);
    let data = aggregate([&a, &b].into_iter());
    assert_eq!(data[0].count.unwrap().value, 14);
    assert_eq!(data[0].status, ActivityStatus::Running);
    assert_eq!(data[1].status, ActivityStatus::Idle);
    assert_eq!(data[2].count, None);
    assert_eq!(data[2].status, ActivityStatus::Unknown);
    b[0].count = None;
    assert!(aggregate([&a, &b].into_iter())[0].partial);
}

#[test]
fn mismatched_root_or_roster_identity_cannot_leak_counts() {
    let mut first = account("first", Some(10));
    Arc::make_mut(first.root.as_mut().unwrap()).account = AccountId("other".into());
    let mut tracker = ActivitiesTracker::default();
    assert_eq!(tracker.account(&first), [ActivityData::default(); 3]);
    let mut view = engine(vec![account("first", Some(10))]);
    view.accounts.insert(
        AccountId("second".into()),
        Arc::new(account("other", Some(99))),
    );
    let data = tracker.global(&view);
    assert_eq!(data[2].count.unwrap().value, 10);
    assert!(data[2].partial);
}

#[test]
fn selected_account_merges_newer_counts_from_matching_global_session() {
    let first = account("first", Some(10));
    let second = account("second", None);
    let mut global = ActivitiesTracker::default();
    global.global(&engine(vec![first.clone(), second.clone()]));
    let observed_at = Instant::now();
    global.accounts.get_mut(&first.account).unwrap().data[0] =
        measured(Unit::EntriesVisited, 123, ActivityStatus::Idle);
    global
        .accounts
        .get_mut(&first.account)
        .unwrap()
        .count_sessions[0] = Some(1);
    global.accounts.get_mut(&first.account).unwrap().count_times[0] = Some(observed_at);
    global.accounts.get_mut(&second.account).unwrap().data[0] =
        measured(Unit::EntriesVisited, 456, ActivityStatus::Idle);
    global
        .accounts
        .get_mut(&second.account)
        .unwrap()
        .count_sessions[0] = Some(1);
    global
        .accounts
        .get_mut(&second.account)
        .unwrap()
        .count_times[0] = Some(observed_at);
    let mut selected = ActivitiesTracker::default();
    selected.account(&first);
    let data = selected.supplement(&first, &global);
    assert_eq!(data[0].count.unwrap().value, 123);
    assert_eq!(data[0].status, ActivityStatus::Unknown);
    selected.accounts.get_mut(&first.account).unwrap().data[0] =
        measured(Unit::EntriesVisited, 999, ActivityStatus::Running);
    selected
        .accounts
        .get_mut(&first.account)
        .unwrap()
        .count_times[0] = Some(observed_at + std::time::Duration::from_secs(1));
    assert_eq!(
        selected.supplement(&first, &global)[0].count.unwrap().value,
        999
    );
    assert_eq!(
        global.accounts[&first.account].data[0].count.unwrap().value,
        123
    );
    global.accounts.get_mut(&first.account).unwrap().data[0]
        .count
        .as_mut()
        .unwrap()
        .value = 124;
    global.accounts.get_mut(&first.account).unwrap().count_times[0] =
        Some(observed_at + std::time::Duration::from_secs(2));
    let updated = selected.supplement(&first, &global);
    assert_eq!(updated[0].count.unwrap().value, 124);
    assert_eq!(updated[0].status, ActivityStatus::Running);
    selected.account(&second);
    assert_eq!(
        selected.supplement(&second, &global)[0]
            .count
            .unwrap()
            .value,
        456
    );
    let mut replacement = second.clone();
    Arc::make_mut(replacement.root.as_mut().unwrap()).session = 2;
    selected.account(&replacement);
    // A previous selected-session value is retained, but a stale global session cannot fill a gap.
    selected.accounts.get_mut(&second.account).unwrap().data[0].count = None;
    assert_eq!(selected.supplement(&replacement, &global)[0].count, None);
    global.global(&engine(vec![first.clone(), replacement.clone()]));
    assert_eq!(selected.supplement(&replacement, &global)[0].count, None);
    let mut wrong_root = first.clone();
    Arc::make_mut(wrong_root.root.as_mut().unwrap()).account = second.account.clone();
    selected.account(&wrong_root);
    assert_eq!(selected.supplement(&wrong_root, &global)[0].count, None);
}
