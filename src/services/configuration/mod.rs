//! Completed setup choices, atomically persisted only after fresh validation.
mod models;
mod storage;
mod synchronization;
mod validation;
use adw::gtk::gio;
use drivesync_engine::Engine;
use gettextrs::gettext;
pub(crate) use models::Configuration;
use storage::{file, write};
pub(crate) use storage::{load, remove};
use synchronization::apply_synchronization;
pub(crate) use synchronization::restore_synchronization;
/// Rechecks account authorization, local access and the exact remote folder before
/// replacing saved choices. Failure leaves any previously completed record intact.
pub(crate) async fn save_checked(
    engine: &Engine,
    value: Configuration,
) -> Result<Configuration, String> {
    let target = file(&value.account_id);
    save_checked_to(engine, value, &target, None).await
}
/// Final setup also applies an optional local nickname through the Accounts API.
pub(crate) async fn save_checked_with_nickname(
    engine: &Engine,
    value: Configuration,
    nickname: &str,
) -> Result<Configuration, String> {
    let target = file(&value.account_id);
    save_checked_to(engine, value, &target, Some(nickname)).await
}
async fn save_checked_to(
    engine: &Engine,
    mut value: Configuration,
    target: &gio::File,
    nickname: Option<&str>,
) -> Result<Configuration, String> {
    if value.local_display_path.is_empty() {
        value.local_display_path = crate::services::local_folder::display(&value.local_uri);
    }
    value.local_uri = crate::services::local_folder::operational_uri(&value.local_uri)
        .await
        .map_err(|_| gettext("The selected folder is unavailable. Choose another folder."))?;
    let account = validation::validate(engine, &value).await?;
    let name = nickname.map(str::trim).filter(|name| !name.is_empty());
    let changed = name.is_some() && name != account.display_name.as_deref();
    if changed {
        super::accounts::rename(engine, value.account_id.clone(), name.map(str::to_owned))
            .await
            .map_err(|e| crate::core::error_messages::engine_error(&e))?;
    }
    if write(target, &value).await.is_err() {
        if changed
            && super::accounts::rename(
                engine,
                value.account_id.clone(),
                account.display_name.clone(),
            )
            .await
            .is_err()
        {
            return Err(gettext("The configuration could not be saved or the previous account name restored. Try again."));
        }
        return Err(gettext("The configuration could not be saved. Try again."));
    }
    apply_synchronization(engine, &value).await;
    Ok(value)
}
#[cfg(test)]
pub(crate) use tests::seed as seed_for_test;
#[cfg(test)]
mod tests;
