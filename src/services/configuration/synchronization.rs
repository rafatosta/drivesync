//! Applies saved roots through the public Engine API.
use super::{load, Configuration};
use adw::gtk::gio;
use drivesync_engine::{Account, Engine, StartSynchronizationRequest};
use gio::prelude::*;
/// Internal application policy, applied equally to newly saved and restored scopes.
/// This bounds effect tasks per session, independently of runner threads or API rates.
const MAX_CONCURRENT_OPERATIONS: std::num::NonZeroUsize = std::num::NonZeroUsize::new(4).unwrap();

pub(super) fn request(config: &Configuration) -> Option<StartSynchronizationRequest> {
    Some(StartSynchronizationRequest {
        max_concurrent_operations: MAX_CONCURRENT_OPERATIONS,
        on_demand: config.on_demand,
        account_id: config.account_id.clone(),
        local_root: gio::File::for_uri(&config.local_uri).path()?,
        remote_root_id: drivesync_engine::models::RemoteId(config.remote_id.clone()),
    })
}

/// Hands completed account scopes to the Engine during application startup.
pub(crate) async fn restore_synchronization(engine: &Engine, accounts: &[Account]) {
    for account in accounts {
        match load(&account.id).await {
            Ok(Some(mut config)) => {
                let Ok(uri) =
                    crate::services::local_folder::operational_uri(&config.local_uri).await
                else {
                    // A missing portal grant is an unavailable root, never an empty tree.
                    retry_restoration(engine.clone(), account.id.clone());
                    continue;
                };
                config.local_uri = uri;
                // Re-encoding also migrates version-1 records without moving their scope data.
                let _ = super::write(&super::storage::file(&account.id), &config).await;
                apply_synchronization(engine, &config).await;
            }
            Ok(None) => {}
            Err(error) if error.matches(gio::IOErrorEnum::InvalidData) => {}
            Err(_) => retry_restoration(engine.clone(), account.id.clone()),
        }
    }
}

pub(super) async fn apply_synchronization(engine: &Engine, config: &Configuration) {
    // The saved URI resolves to the sandbox-visible document-portal path when applicable.
    if let Some(request) = request(config) {
        if engine
            .configure_synchronization_with_preferences(request.clone(), config.preferences)
            .await
            .is_ok()
        {
            let native = crate::services::local_folder::native_path(&config.local_uri);
            crate::services::desktop_integration::configured_root(
                &config.account_id,
                native.as_deref(),
            );
            if native.is_none() {
                retry_native_publication(config.account_id.clone());
            }
        } else {
            retry_restoration(engine.clone(), config.account_id.clone());
        }
    }
}

fn retry_restoration(engine: Engine, account_id: drivesync_engine::AccountId) {
    adw::gtk::glib::spawn_future_local(async move {
        loop {
            adw::gtk::glib::timeout_future(std::time::Duration::from_secs(15)).await;
            let mut config = match load(&account_id).await {
                Ok(Some(config)) => config,
                Ok(None) => break,
                Err(error) if error.matches(gio::IOErrorEnum::InvalidData) => break,
                Err(_) => continue,
            };
            let Ok(uri) = crate::services::local_folder::operational_uri(&config.local_uri).await
            else {
                continue;
            };
            config.local_uri = uri;
            let _ = super::write(&super::storage::file(&account_id), &config).await;
            if let Some(request) = request(&config) {
                if engine
                    .configure_synchronization_with_preferences(request.clone(), config.preferences)
                    .await
                    .is_ok()
                {
                    let native = crate::services::local_folder::native_path(&config.local_uri);
                    crate::services::desktop_integration::configured_root(
                        &account_id,
                        native.as_deref(),
                    );
                    if native.is_some() {
                        break;
                    }
                }
            } else {
                break;
            }
        }
    });
}

/// Retries only host-path metadata publication; an operational Engine session
/// must not be reconfigured because the desktop namespace is temporarily hidden.
fn retry_native_publication(account_id: drivesync_engine::AccountId) {
    adw::gtk::glib::spawn_future_local(async move {
        loop {
            adw::gtk::glib::timeout_future(std::time::Duration::from_secs(15)).await;
            let config = match load(&account_id).await {
                Ok(Some(config)) => config,
                Ok(None) => break,
                Err(error) if error.matches(gio::IOErrorEnum::InvalidData) => break,
                Err(_) => continue,
            };
            let native = crate::services::local_folder::native_path(&config.local_uri);
            crate::services::desktop_integration::configured_root(
                &account_id,
                native.as_deref(),
            );
            if native.is_some() {
                break;
            }
        }
    });
}
