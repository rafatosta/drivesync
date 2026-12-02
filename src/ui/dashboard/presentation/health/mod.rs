//! Functional health interpretation of the Engine's immutable public views.
pub(in crate::ui::dashboard) mod models;
use drivesync_engine::sync_view::{AccountView, Convergence, EngineView, Lifecycle};
use drivesync_engine::Account;
use models::{AccountHealthData, SyncHealth};

/// Interpret an account without treating routine work or verification as a problem.
pub(in crate::ui::dashboard) fn account(view: &AccountView) -> SyncHealth {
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
pub(in crate::ui::dashboard) fn global(view: &EngineView) -> SyncHealth {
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

/// Join the linked account roster with the latest public synchronization view.
pub(in crate::ui::dashboard) fn accounts(
    roster: &[Account],
    view: Option<&EngineView>,
) -> Vec<AccountHealthData> {
    let providers = crate::services::setup::list_providers();
    roster
        .iter()
        .map(|account| {
            let provider = providers
                .iter()
                .find(|provider| provider.id == account.provider);
            AccountHealthData {
                id: account.id.0.clone(),
                display_name: account
                    .display_name
                    .as_deref()
                    .filter(|name| !name.trim().is_empty())
                    .or(account
                        .email
                        .as_deref()
                        .filter(|email| !email.trim().is_empty()))
                    .unwrap_or(&account.provider_user_id)
                    .to_string(),
                provider_name: provider
                    .map(|provider| provider.name.clone())
                    .unwrap_or_else(|| account.provider.0.clone()),
                provider_icon_svg: provider.map(|provider| provider.icon_svg.to_string()),
                health: view
                    .and_then(|view| view.accounts.get(&account.id))
                    .map_or(SyncHealth::NeedsAttention, |view| self::account(view)),
                storage: None,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests;
