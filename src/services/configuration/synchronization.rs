//! Applies saved roots through the public Engine API.
use super::{load, Configuration};
use adw::gtk::gio;
use drivesync_engine::{Account, Engine, StartSynchronizationRequest};
use gio::prelude::*;
use std::{cell::RefCell, collections::HashMap, rc::Rc};

#[derive(Default)]
struct RecoveryState {
    next_id: u64,
    tasks: HashMap<drivesync_engine::AccountId, (u64, adw::gtk::glib::JoinHandle<()>)>,
}

#[derive(Clone, Default)]
struct RecoveryCoordinator(Rc<RefCell<RecoveryState>>);

thread_local! {
    /// One replaceable recovery task per account, owned by the GTK main context.
    static RECOVERY_TASKS: RecoveryCoordinator = RecoveryCoordinator::default();
}

impl RecoveryCoordinator {
    fn start(
        &self,
        account_id: drivesync_engine::AccountId,
        task: impl FnOnce(u64, Self, drivesync_engine::AccountId) + 'static,
    ) {
        let id = {
            let mut state = self.0.borrow_mut();
            if let Some((_, previous)) = state.tasks.remove(&account_id) {
                previous.abort();
            }
            state.next_id = state.next_id.wrapping_add(1).max(1);
            state.next_id
        };
        task(id, self.clone(), account_id);
    }

    fn finish(&self, account_id: &drivesync_engine::AccountId, id: u64) {
        let mut state = self.0.borrow_mut();
        if state
            .tasks
            .get(account_id)
            .is_some_and(|(current, _)| *current == id)
        {
            state.tasks.remove(account_id);
        }
    }

    fn active(&self, account_id: &drivesync_engine::AccountId, id: u64) -> bool {
        self.0
            .borrow()
            .tasks
            .get(account_id)
            .is_some_and(|(current, _)| *current == id)
    }
}

struct RecoveryTaskGuard {
    coordinator: RecoveryCoordinator,
    account_id: drivesync_engine::AccountId,
    id: u64,
}

impl Drop for RecoveryTaskGuard {
    fn drop(&mut self) {
        self.coordinator.finish(&self.account_id, self.id);
    }
}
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
    let task_account = account_id.clone();
    RECOVERY_TASKS.with(|coordinator| {
        coordinator.start(
            task_account.clone(),
            move |task_id, task_coordinator, registered_account| {
                let guard = RecoveryTaskGuard {
                    coordinator: task_coordinator.clone(),
                    account_id: registered_account.clone(),
                    id: task_id,
                };
                let future_coordinator = task_coordinator.clone();
                let future_account = registered_account.clone();
                let handle = adw::gtk::glib::spawn_future_local(async move {
                    let _guard = guard;
                    loop {
                        if !future_coordinator.active(&future_account, task_id) {
                            break;
                        }
                        adw::gtk::glib::timeout_future(std::time::Duration::from_secs(15)).await;
                        if !future_coordinator.active(&future_account, task_id) {
                            break;
                        }
                        let mut config = match load(&account_id).await {
                            Ok(Some(config)) => config,
                            Ok(None) => break,
                            Err(error) if error.matches(gio::IOErrorEnum::InvalidData) => break,
                            Err(_) => continue,
                        };
                        let Ok(uri) =
                            crate::services::local_folder::operational_uri(&config.local_uri).await
                        else {
                            continue;
                        };
                        config.local_uri = uri;
                        let _ = super::write(&super::storage::file(&account_id), &config).await;
                        if let Some(request) = request(&config) {
                            if engine
                                .configure_synchronization_with_preferences(
                                    request.clone(),
                                    config.preferences,
                                )
                                .await
                                .is_ok()
                            {
                                let native =
                                    crate::services::local_folder::native_path(&config.local_uri);
                                crate::services::desktop_integration::configured_root(
                                    &account_id,
                                    native.as_deref(),
                                );
                                // The operational session is now live. Restoration ends here;
                                // only the metadata publisher may retry portal path discovery.
                                future_coordinator.finish(&future_account, task_id);
                                if native.is_none() {
                                    retry_native_publication(account_id.clone());
                                }
                                break;
                            }
                        } else {
                            break;
                        }
                    }
                });
                let mut state = task_coordinator.0.borrow_mut();
                if state
                    .tasks
                    .get(&registered_account)
                    .is_none_or(|(current, _)| *current != task_id)
                {
                    handle.abort();
                } else {
                    state.tasks.insert(registered_account, (task_id, handle));
                }
            },
        )
    });
}

/// Retries only host-path metadata publication; an operational Engine session
/// must not be reconfigured because the desktop namespace is temporarily hidden.
fn retry_native_publication(account_id: drivesync_engine::AccountId) {
    let task_account = account_id.clone();
    RECOVERY_TASKS.with(|coordinator| {
        coordinator.start(
            task_account.clone(),
            move |task_id, task_coordinator, registered_account| {
                let guard = RecoveryTaskGuard {
                    coordinator: task_coordinator.clone(),
                    account_id: registered_account.clone(),
                    id: task_id,
                };
                let future_coordinator = task_coordinator.clone();
                let future_account = registered_account.clone();
                let handle = adw::gtk::glib::spawn_future_local(async move {
                    let _guard = guard;
                    loop {
                        if !future_coordinator.active(&future_account, task_id) {
                            break;
                        }
                        adw::gtk::glib::timeout_future(std::time::Duration::from_secs(15)).await;
                        if !future_coordinator.active(&future_account, task_id) {
                            break;
                        }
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
                let mut state = task_coordinator.0.borrow_mut();
                if state
                    .tasks
                    .get(&registered_account)
                    .is_none_or(|(current, _)| *current != task_id)
                {
                    handle.abort();
                } else {
                    state.tasks.insert(registered_account, (task_id, handle));
                }
            },
        )
    });
}
