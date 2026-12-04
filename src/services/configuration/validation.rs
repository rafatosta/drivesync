//! Fresh read-only checks before a configuration transaction.
use super::Configuration;
use drivesync_engine::{Account, AccountState, Engine, ListAccountsRequest};
use gettextrs::gettext;
pub(super) async fn validate(engine: &Engine, value: &Configuration) -> Result<Account, String> {
    Configuration::decode(&value.account_id, &value.encode())
        .map_err(|_| gettext("The configuration is incomplete."))?;
    let accounts = engine
        .list_accounts(ListAccountsRequest { provider: None })
        .await
        .map_err(|e| crate::core::error_messages::engine_error(&e))?;
    let Some(account) = accounts
        .accounts
        .iter()
        .find(|a| a.id == value.account_id && a.state == AccountState::Connected)
    else {
        return Err(gettext("Authorize your account before completing setup."));
    };
    crate::services::setup::check_local_folder(&value.local_uri)
        .await
        .map_err(|_| gettext("The selected folder is unavailable. Choose another folder."))?;
    engine
        .remote_folder(value.account_id.clone(), value.remote_id.clone())
        .await
        .map_err(|e| crate::core::error_messages::engine_error(&e))?;
    Ok(account.clone())
}
