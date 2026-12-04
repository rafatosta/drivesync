//! Functional health interpretation of the Engine's immutable public views.
pub(in crate::ui::dashboard) mod models;
pub(in crate::ui::dashboard) use crate::services::sync_health::{account, global};
use drivesync_engine::sync_view::EngineView;
use drivesync_engine::Account;
use models::{AccountHealthData, SyncHealth};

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
