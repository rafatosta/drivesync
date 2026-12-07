//! Shared functional health classification for desktop consumers.
use drivesync_engine::sync_view::{AccountView, Convergence, EngineView, Lifecycle};

/// Functional health, independent of the current operational activity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SyncHealth {
    Healthy,
    Checking,
    Pending,
    NeedsAttention,
    #[allow(
        dead_code,
        reason = "The public Engine view has no historical first-sync evidence"
    )]
    InitialSync,
}

/// Interpret an account without treating routine work or verification as a problem.
pub(crate) fn account(view: &AccountView) -> SyncHealth {
    let state = &view.state;
    if state.available
        && !state.attention.has_problem()
        && matches!(state.lifecycle, Lifecycle::NotStarted | Lifecycle::Starting)
        && state.convergence != Convergence::CannotConfirm
    {
        return SyncHealth::Checking;
    }
    if !state.available
        || state.attention.failures > 0
        || (view.root.is_none() && state.lifecycle != Lifecycle::Starting)
        || !matches!(state.lifecycle, Lifecycle::Active | Lifecycle::Starting)
        || state.convergence == Convergence::CannotConfirm
    {
        return SyncHealth::NeedsAttention;
    }
    if state.attention.conflicts > 0 || state.attention.intervention {
        return SyncHealth::Pending;
    }
    if state.lifecycle == Lifecycle::Starting {
        return SyncHealth::Checking;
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
        return SyncHealth::Checking;
    }
    SyncHealth::Healthy
}

/// Aggregate all known accounts conservatively; the view has no configuration roster.
pub(crate) fn global(view: &EngineView) -> SyncHealth {
    if view.accounts.is_empty() {
        return if view.state.available {
            SyncHealth::Checking
        } else {
            SyncHealth::NeedsAttention
        };
    }
    let mut health = SyncHealth::Healthy;
    for view in view.accounts.values() {
        match account(view) {
            SyncHealth::NeedsAttention => return SyncHealth::NeedsAttention,
            SyncHealth::Pending => health = SyncHealth::Pending,
            SyncHealth::Checking if health == SyncHealth::Healthy => health = SyncHealth::Checking,
            SyncHealth::Checking | SyncHealth::Healthy | SyncHealth::InitialSync => {}
        }
    }
    health
}
