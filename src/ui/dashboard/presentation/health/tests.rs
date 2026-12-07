use super::*;
use drivesync_engine::{models::SyncRootId, sync_view::*, AccountId};
use std::{collections::BTreeMap, sync::Arc, time::Instant};

fn sample(id: &str) -> AccountView {
    let account = AccountId(id.into());
    let state = State {
        functional: Functional::Checking,
        lifecycle: Lifecycle::Active,
        operational: Operational::Working,
        convergence: Convergence::Checking,
        available: true,
        attention: Attention::default(),
        summary: Summary::Checking,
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
            coverage: Coverage::Indeterminate,
            primary: None,
            quantities: vec![],
        },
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
            ignored_items: 0,
            preferences: Default::default(),
            converged_items: 0,
            inventory_items: 0,
            unresolved_conflicts: 0,
            unconfirmed_operations: 0,
        }),
    };
    AccountView {
        account,
        revision: 1,
        state,
        root: Some(Arc::new(root)),
    }
}

fn aggregate(views: Vec<AccountView>) -> EngineView {
    let mut engine = EngineView {
        revision: 1,
        state: sample("state").state,
        accounts: BTreeMap::new(),
        active_accounts: 0,
        working_accounts: 0,
        waiting_accounts: 0,
        attention_accounts: 0,
        actions: vec![],
        featured: None,
        progress: Coverage::Unavailable,
    };
    for view in views {
        engine.accounts.insert(view.account.clone(), Arc::new(view));
    }
    engine
}

#[test]
fn normal_activity_and_pending_work_do_not_change_health() {
    let mut view = sample("a");
    Arc::make_mut(view.root.as_mut().unwrap())
        .audit
        .as_mut()
        .unwrap()
        .current = false;
    for (summary, convergence, operation) in [
        (
            Summary::Checking,
            Convergence::Checking,
            Operational::Working,
        ),
        (
            Summary::Synchronizing,
            Convergence::Pending,
            Operational::Working,
        ),
        (Summary::Waiting, Convergence::Pending, Operational::Waiting),
        (
            Summary::Synchronized,
            Convergence::Confirmed,
            Operational::Idle,
        ),
        (
            Summary::Unverified,
            Convergence::Unverified,
            Operational::Idle,
        ),
    ] {
        view.state.summary = summary;
        view.state.convergence = convergence;
        view.state.operational = operation;
        view.state.attention.pending = 2;
        view.state.attention.unconfirmed_effects = true;
        assert_eq!(account(&view), SyncHealth::Healthy);
    }
}

#[test]
fn problems_precede_work_and_recovery_clears_them() {
    let mut view = sample("a");
    view.state.attention.conflicts = 1;
    assert_eq!(account(&view), SyncHealth::Pending);
    view.state.attention.failures = 1;
    assert_eq!(account(&view), SyncHealth::NeedsAttention);
    view.state.attention = Attention::default();
    assert_eq!(account(&view), SyncHealth::Healthy);
    view.state.attention.intervention = true;
    assert_eq!(account(&view), SyncHealth::Pending);
    view.state.available = false;
    assert_eq!(account(&view), SyncHealth::NeedsAttention);
}

#[test]
fn global_precedence_and_insufficient_evidence() {
    let a = sample("a");
    let mut b = sample("b");
    assert_eq!(global(&aggregate(vec![])), SyncHealth::Checking);
    assert_eq!(
        global(&aggregate(vec![a.clone(), b.clone()])),
        SyncHealth::Healthy
    );
    b.state.attention.conflicts = 1;
    assert_eq!(
        global(&aggregate(vec![a.clone(), b.clone()])),
        SyncHealth::Pending
    );
    b.state.attention.failures = 1;
    assert_eq!(
        global(&aggregate(vec![a.clone(), b])),
        SyncHealth::NeedsAttention
    );
    let mut absent = a;
    absent.root = None;
    assert_eq!(account(&absent), SyncHealth::NeedsAttention);
    absent.state.lifecycle = Lifecycle::Starting;
    assert_eq!(account(&absent), SyncHealth::Checking);
    absent.state.convergence = Convergence::CannotConfirm;
    assert_eq!(global(&aggregate(vec![absent])), SyncHealth::NeedsAttention);
    let mut no_audit = sample("new");
    Arc::make_mut(no_audit.root.as_mut().unwrap()).audit = None;
    assert_eq!(account(&no_audit), SyncHealth::Checking);
}

#[test]
fn roster_join_keeps_order_and_missing_evidence_is_not_healthy() {
    use drivesync_engine::{AccountState, ProviderId, Timestamp};
    let make = |id: &str| Account {
        id: AccountId(id.into()),
        provider: ProviderId("google".into()),
        provider_user_id: id.into(),
        display_name: Some("  ".into()),
        email: Some(format!("{id}@example.invalid")),
        state: AccountState::Connected,
        created_at: Timestamp { unix_millis: 0 },
        updated_at: Timestamp { unix_millis: 0 },
    };
    let roster = vec![make("missing"), make("known")];
    let view = aggregate(vec![sample("known")]);
    let result = accounts(&roster, Some(&view));
    assert_eq!(
        result.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
        ["missing", "known"]
    );
    assert_eq!(result[0].display_name, "missing@example.invalid");
    assert_eq!(result[0].health, SyncHealth::Checking);
    assert_eq!(result[1].health, SyncHealth::Healthy);
    assert!(result.iter().all(|a| a.storage.is_none()));
    assert!(accounts(&roster, None)
        .iter()
        .all(|a| a.health == SyncHealth::Checking));
    let mut activity = sample("known");
    activity.state.operational = Operational::Waiting;
    activity.state.summary = Summary::Synchronizing;
    activity.state.convergence = Convergence::Pending;
    activity.state.attention.pending = 3;
    assert_eq!(accounts(&roster, Some(&aggregate(vec![activity]))), result);
}

#[test]
fn verification_without_an_audit_is_neutral_until_problems_or_confirmation() {
    let mut view = sample("recovering");
    Arc::make_mut(view.root.as_mut().unwrap()).audit = None;
    for lifecycle in [Lifecycle::Starting, Lifecycle::Active] {
        view.state.lifecycle = lifecycle;
        assert_eq!(account(&view), SyncHealth::Checking);
        assert!(!account(&view).presentation().4);
    }
    for reverse in [false, true] {
        let mut views = vec![sample("healthy"), view.clone()];
        if reverse {
            views.reverse();
        }
        assert_eq!(global(&aggregate(views)), SyncHealth::Checking);
        let mut problem = sample("blocked");
        problem.state.attention.intervention = true;
        let mut views = vec![view.clone(), problem];
        if reverse {
            views.reverse();
        }
        assert_eq!(global(&aggregate(views)), SyncHealth::Pending);
    }
    view.state.attention.failures = 1;
    assert_eq!(account(&view), SyncHealth::NeedsAttention);
    view.state.attention = Attention::default();
    view.state.convergence = Convergence::CannotConfirm;
    assert_eq!(account(&view), SyncHealth::NeedsAttention);
    view.state.convergence = Convergence::Confirmed;
    Arc::make_mut(view.root.as_mut().unwrap()).audit =
        sample("confirmed").root.as_ref().unwrap().audit.clone();
    assert_eq!(account(&view), SyncHealth::Healthy);
}

#[test]
fn account_initialization_is_neutral_without_hiding_reported_failures() {
    let mut view = sample("initializing");
    view.root = None;
    view.state.lifecycle = Lifecycle::NotStarted;
    view.state.convergence = Convergence::Unverified;
    assert_eq!(account(&view), SyncHealth::Checking);
    view.state.attention.failures = 1;
    assert_eq!(account(&view), SyncHealth::NeedsAttention);
    view.state.attention = Attention::default();
    view.state.available = false;
    assert_eq!(account(&view), SyncHealth::NeedsAttention);
    let mut empty = aggregate(vec![]);
    empty.state.available = false;
    assert_eq!(global(&empty), SyncHealth::NeedsAttention);
}
