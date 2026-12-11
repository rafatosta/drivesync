//! Account operations consumed by UI controllers; credentials stay in the engine.
use drivesync_engine::*;
/// Begins provider-specific authorization through the public connection API.
pub(crate) async fn begin(
    engine: &Engine,
    account_id: Option<AccountId>,
) -> EngineResult<BeginGoogleSignInResult> {
    engine
        .begin_google_sign_in(BeginGoogleSignInRequest { account_id })
        .await
}
/// Imports a user-selected desktop file and prepares its OAuth attempt.
pub(crate) async fn begin_personal(
    engine: &Engine,
    account_id: Option<AccountId>,
    path: std::path::PathBuf,
) -> EngineResult<BeginGoogleSignInResult> {
    engine
        .begin_personal_google_sign_in(BeginGoogleSignInRequest { account_id }, path)
        .await
}
/// Waits for authorization and secure account persistence.
pub(crate) async fn finish(
    engine: &Engine,
    connection_id: GoogleSignInId,
) -> EngineResult<FinishGoogleSignInResult> {
    let result = engine
        .finish_google_sign_in(FinishGoogleSignInRequest { connection_id })
        .await?;
    if !result.created {
        super::configuration::restore_synchronization(
            engine,
            std::slice::from_ref(&result.account),
        )
        .await;
    }
    Ok(result)
}
/// Cancels an attempt without promising rollback of persistence already underway.
pub(crate) fn cancel(engine: &Engine, connection_id: GoogleSignInId) -> bool {
    engine
        .cancel_google_sign_in(CancelGoogleSignInRequest { connection_id })
        .cancelled
}
/// Opens the public authorization URL without retaining it in persistent storage.
pub(crate) async fn open_authorization_url(url: &str) -> Result<(), adw::gtk::glib::Error> {
    adw::gtk::gio::AppInfo::launch_default_for_uri_future(
        url,
        None::<&adw::gtk::gio::AppLaunchContext>,
    )
    .await
}
/// Opens Google's personal provisioning page; consent and download remain manual.
pub(crate) async fn open_personal_credentials() -> Result<(), adw::gtk::glib::Error> {
    open_authorization_url("https://console.cloud.google.com/auth/overview/personal?clientType=desktop&apis=drive.googleapis.com&projectName=DriveSync&clientName=DriveSync&isAgent=false").await
}
/// Changes only the local display name and returns the authoritative saved record.
pub(crate) async fn rename(
    engine: &Engine,
    account_id: AccountId,
    display_name: Option<String>,
) -> EngineResult<Account> {
    engine
        .update_account(UpdateAccountRequest {
            account_id,
            display_name,
        })
        .await
        .map(|result| result.account)
}

/// Removes credentials and metadata before the completed configuration.
pub(crate) async fn disconnect(engine: &Engine, account_id: AccountId) -> EngineResult<bool> {
    engine
        .disconnect_account(RemoveAccountRequest {
            account_id: account_id.clone(),
        })
        .await?;
    Ok(super::configuration::remove(&account_id).await.is_ok())
}
