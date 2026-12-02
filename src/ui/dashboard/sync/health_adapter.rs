//! Functional health interpretation of the Engine's immutable public views.
use super::health::SyncHealth;
use drivesync_engine::sync_view::{AccountView, Convergence, EngineView, Lifecycle};

/// Interpret an account without treating routine work or verification as a problem.
pub fn account(view: &AccountView) -> SyncHealth {
    let state = &view.state;
    if !state.available
        || state.attention.failures > 0
        || view.root.is_none()
        || state.lifecycle != Lifecycle::Active
        || state.convergence == Convergence::CannotConfirm
    {
        return SyncHealth::NeedsAttention;
    }
    if state.attention.conflicts > 0 || state.attention.intervention {
        return SyncHealth::Pending;
    }
    // A prior successful audit establishes that this active scope has worked;
    // its horizon need not remain current during normal changes and transfers.
    if !view
        .root
        .as_ref()
        .and_then(|root| root.audit.as_ref())
        .is_some_and(|audit| {
            audit.complete
                && audit.coverage_complete
                && audit.unresolved_conflicts == 0
                && audit.unconfirmed_operations == 0
        })
    {
        return SyncHealth::NeedsAttention;
    }
    SyncHealth::Healthy
}

/// Aggregate all known accounts conservatively; the view has no configuration roster.
pub fn global(view: &EngineView) -> SyncHealth {
    if view.accounts.is_empty() {
        return SyncHealth::NeedsAttention;
    }
    let mut health = SyncHealth::Healthy;
    for view in view.accounts.values() {
        match account(view) {
            SyncHealth::NeedsAttention => return SyncHealth::NeedsAttention,
            SyncHealth::Pending => health = SyncHealth::Pending,
            SyncHealth::Healthy | SyncHealth::InitialSync => {}
        }
    }
    health
}

#[cfg(test)]
mod tests {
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
        assert_eq!(global(&aggregate(vec![])), SyncHealth::NeedsAttention);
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
        assert_eq!(account(&absent), SyncHealth::NeedsAttention);
        absent.state.convergence = Convergence::CannotConfirm;
        assert_eq!(global(&aggregate(vec![absent])), SyncHealth::NeedsAttention);
        let mut no_audit = sample("new");
        Arc::make_mut(no_audit.root.as_mut().unwrap()).audit = None;
        assert_eq!(account(&no_audit), SyncHealth::NeedsAttention);
    }
}
