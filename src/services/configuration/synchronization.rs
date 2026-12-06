//! Applies saved roots through the public Engine API.
use super::{load, Configuration};
use adw::gtk::gio;
use drivesync_engine::{Account, Engine, StartSynchronizationRequest};
use gio::prelude::*;
/// Hands completed account scopes to the Engine during application startup.
pub(crate) async fn restore_synchronization(engine: &Engine, accounts: &[Account]) {
    for account in accounts {
        if let Ok(Some(config)) = load(&account.id).await {
            apply_synchronization(engine, &config).await;
        }
    }
}

pub(super) async fn apply_synchronization(engine: &Engine, config: &Configuration) {
    // Configuration validation guarantees a native path. The Engine publishes startup failures
    // separately from the result of saving the settings.
    if let Some(local_root) = gio::File::for_uri(&config.local_uri).path() {
        crate::services::desktop_integration::configured_root(
            &config.account_id,
            Some(&local_root),
        );
        let _ = engine
            .configure_synchronization(StartSynchronizationRequest {
                max_concurrent_operations: std::num::NonZeroUsize::MIN,
                on_demand: config.on_demand,
                account_id: config.account_id.clone(),
                local_root,
                remote_root_id: drivesync_engine::models::RemoteId(config.remote_id.clone()),
            })
            .await;
    }
}
