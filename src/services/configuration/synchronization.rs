//! Applies saved roots through the public Engine API.
use super::{load, Configuration};
use adw::gtk::gio;
use drivesync_engine::{Account, Engine, StartSynchronizationRequest};
use gio::prelude::*;
use std::future::Future;
use std::{cell::RefCell, collections::HashMap, rc::Rc};

#[derive(Default)]
struct RecoveryState {
    next_id: u64,
    tasks: HashMap<drivesync_engine::AccountId, RecoveryEntry>,
}

struct RecoveryEntry {
    id: u64,
    handle: Option<adw::gtk::glib::JoinHandle<()>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RecoveryTicket(u64);

struct RecoveryTaskGuard {
    coordinator: RecoveryCoordinator,
    account_id: drivesync_engine::AccountId,
    ticket: RecoveryTicket,
}

#[derive(Clone)]
struct RecoveryCoordinator(Rc<RefCell<RecoveryState>>);

thread_local! {
    /// One replaceable recovery task per account, owned by the GTK main context.
    static RECOVERY_TASKS: RecoveryCoordinator = RecoveryCoordinator::default();
}

impl Default for RecoveryCoordinator {
    fn default() -> Self {
        Self(Rc::new(RefCell::new(RecoveryState::default())))
    }
}

impl RecoveryCoordinator {
    fn spawn<F, Fut>(&self, account_id: drivesync_engine::AccountId, build: F) -> RecoveryTicket
    where
        F: FnOnce(RecoveryTicket, Self) -> Fut,
        Fut: Future<Output = ()> + 'static,
    {
        let (ticket, previous) = {
            let mut state = self.0.borrow_mut();
            let previous = state
                .tasks
                .remove(&account_id)
                .and_then(|entry| entry.handle);
            state.next_id = state.next_id.wrapping_add(1).max(1);
            let ticket = RecoveryTicket(state.next_id);
            state.tasks.insert(
                account_id.clone(),
                RecoveryEntry {
                    id: ticket.0,
                    handle: None,
                },
            );
            (ticket, previous)
        };
        // Dropping/cancelling GLib work can run destructors; never do that while the
        // RefCell is mutably borrowed, since task guards call finish() from Drop.
        if let Some(previous) = previous {
            previous.abort();
        }
        let handle = adw::gtk::glib::spawn_future_local(build(ticket, self.clone()));
        let mut state = self.0.borrow_mut();
        if let Some(entry) = state
            .tasks
            .get_mut(&account_id)
            .filter(|entry| entry.id == ticket.0)
        {
            entry.handle = Some(handle);
        } else {
            drop(state);
            handle.abort();
        }
        ticket
    }

    fn finish(&self, account_id: &drivesync_engine::AccountId, ticket: RecoveryTicket) {
        let removed = {
            let mut state = self.0.borrow_mut();
            if state
                .tasks
                .get(account_id)
                .is_some_and(|entry| entry.id == ticket.0)
            {
                state.tasks.remove(account_id)
            } else {
                None
            }
        };
        drop(removed);
    }

    fn is_current(&self, account_id: &drivesync_engine::AccountId, ticket: RecoveryTicket) -> bool {
        self.0
            .borrow()
            .tasks
            .get(account_id)
            .is_some_and(|entry| entry.id == ticket.0)
    }
}

impl Drop for RecoveryTaskGuard {
    fn drop(&mut self) {
        self.coordinator.finish(&self.account_id, self.ticket);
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

fn recoverable_start_error(error: &drivesync_engine::EngineError) -> bool {
    error.retryable
        || matches!(
            error.kind,
            drivesync_engine::EngineErrorKind::Synchronization(
                drivesync_engine::SynchronizationErrorKind::LocalRootUnavailable
                    | drivesync_engine::SynchronizationErrorKind::InventoryUnavailable
                    | drivesync_engine::SynchronizationErrorKind::RootInUse
            )
        )
}

fn retry_restoration(engine: Engine, account_id: drivesync_engine::AccountId) {
    RECOVERY_TASKS.with(|coordinator| {
        coordinator.spawn(
            account_id.clone(),
            move |ticket, task_coordinator| async move {
                let _guard = RecoveryTaskGuard {
                    coordinator: task_coordinator.clone(),
                    account_id: account_id.clone(),
                    ticket,
                };
                for attempt in 0..12 {
                    if !task_coordinator.is_current(&account_id, ticket) {
                        break;
                    }
                    let delay = std::time::Duration::from_secs((2_u64 << attempt).min(30));
                    adw::gtk::glib::timeout_future(delay).await;
                    if !task_coordinator.is_current(&account_id, ticket) {
                        break;
                    }
                    let mut config = match load(&account_id).await {
                        Ok(Some(config)) => config,
                        Ok(None) => break,
                        Err(error) if error.matches(gio::IOErrorEnum::InvalidData) => break,
                        Err(_) => continue,
                    };
                    let uri =
                        match crate::services::local_folder::operational_uri(&config.local_uri)
                            .await
                        {
                            Ok(uri) => uri,
                            Err(error) if error.matches(gio::IOErrorEnum::Failed) => continue,
                            // Revoked grants and missing directories require user repair;
                            // identity mismatches are rejected by Engine admission below.
                            Err(_) => break,
                        };
                    config.local_uri = uri;
                    let _ = super::write(&super::storage::file(&account_id), &config).await;
                    let Some(request) = request(&config) else {
                        break;
                    };
                    if let Err(error) = engine
                        .configure_synchronization_with_preferences(request, config.preferences)
                        .await
                    {
                        if recoverable_start_error(&error) {
                            continue;
                        }
                        break;
                    }
                    let native = crate::services::local_folder::native_path(&config.local_uri);
                    crate::services::desktop_integration::configured_root(
                        &account_id,
                        native.as_deref(),
                    );
                    // Starting publication replaces this ticket. Its guard cannot erase
                    // the new task because finalization is conditional on the ticket ID.
                    if native.is_none() {
                        retry_native_publication(account_id.clone());
                    }
                    break;
                }
            },
        );
    });
}

/// Retries only host-path metadata publication; an operational Engine session
/// must not be reconfigured because the desktop namespace is temporarily hidden.
fn retry_native_publication(account_id: drivesync_engine::AccountId) {
    RECOVERY_TASKS.with(|coordinator| {
        coordinator.spawn(
            account_id.clone(),
            move |ticket, task_coordinator| async move {
                let _guard = RecoveryTaskGuard {
                    coordinator: task_coordinator.clone(),
                    account_id: account_id.clone(),
                    ticket,
                };
                for attempt in 0..12 {
                    if !task_coordinator.is_current(&account_id, ticket) {
                        break;
                    }
                    let delay = std::time::Duration::from_secs((2_u64 << attempt).min(30));
                    adw::gtk::glib::timeout_future(delay).await;
                    if !task_coordinator.is_current(&account_id, ticket) {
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
            },
        );
    });
}

#[cfg(test)]
mod recovery_tests {
    use super::*;
    use adw::gtk::glib::{self, MainContext};
    use std::cell::Cell;

    fn account(value: &str) -> drivesync_engine::AccountId {
        drivesync_engine::AccountId(value.into())
    }

    fn in_context(run: impl FnOnce(&MainContext)) {
        let context = MainContext::new();
        context.with_thread_default(|| run(&context)).unwrap();
    }

    fn drain(context: &MainContext) {
        context.block_on(glib::timeout_future(std::time::Duration::from_millis(10)));
    }

    #[test]
    fn first_task_is_registered_and_runs_in_glib_context() {
        in_context(|context| {
            let coordinator = RecoveryCoordinator::default();
            let account = account("first");
            let ran = Rc::new(Cell::new(false));
            let task_ran = ran.clone();
            let task_account = account.clone();
            let ticket =
                coordinator.spawn(account.clone(), move |ticket, coordinator| async move {
                    let _guard = RecoveryTaskGuard {
                        coordinator,
                        account_id: task_account,
                        ticket,
                    };
                    task_ran.set(true);
                });
            assert!(coordinator.is_current(&account, ticket));
            drain(context);
            assert!(
                ran.get(),
                "the future must execute on the GLib main context"
            );
            assert!(!coordinator.is_current(&account, ticket));
        });
    }

    #[test]
    fn replacement_cancels_previous_and_old_finalization_preserves_new_task() {
        in_context(|context| {
            let coordinator = RecoveryCoordinator::default();
            let account = account("replace");
            let old_ran = Rc::new(Cell::new(false));
            let old_cancelled = Rc::new(Cell::new(false));
            let new_ran = Rc::new(Cell::new(false));
            let old_task_ran = old_ran.clone();
            let old_task_cancelled = old_cancelled.clone();
            let old_account = account.clone();
            let old_ticket =
                coordinator.spawn(account.clone(), move |ticket, coordinator| async move {
                    let _guard = RecoveryTaskGuard {
                        coordinator,
                        account_id: old_account,
                        ticket,
                    };
                    old_task_ran.set(true);
                    struct OnDrop(Rc<Cell<bool>>);
                    impl Drop for OnDrop {
                        fn drop(&mut self) {
                            self.0.set(true);
                        }
                    }
                    let _cancelled = OnDrop(old_task_cancelled);
                    glib::timeout_future(std::time::Duration::from_secs(60)).await;
                });
            // Poll the old task until it is suspended in its GLib timeout.
            context.block_on(glib::timeout_future(std::time::Duration::from_millis(2)));
            assert!(old_ran.get());
            let new_task_ran = new_ran.clone();
            let new_account = account.clone();
            let new_ticket =
                coordinator.spawn(account.clone(), move |ticket, coordinator| async move {
                    let _guard = RecoveryTaskGuard {
                        coordinator,
                        account_id: new_account,
                        ticket,
                    };
                    new_task_ran.set(true);
                });
            assert_ne!(old_ticket, new_ticket);
            assert!(coordinator.is_current(&account, new_ticket));
            drain(context);
            assert!(
                old_cancelled.get(),
                "replacement aborts the suspended old future"
            );
            assert!(new_ran.get(), "the replacement must execute");
            assert!(!coordinator.is_current(&account, new_ticket));
        });
    }

    #[test]
    fn restoration_to_native_publication_replaces_the_slot_safely() {
        in_context(|context| {
            let coordinator = RecoveryCoordinator::default();
            let account = account("transition");
            let publication_ran = Rc::new(Cell::new(false));
            let first_coordinator = coordinator.clone();
            let publication = publication_ran.clone();
            let restoration_account = account.clone();
            let restoration =
                coordinator.spawn(account.clone(), move |ticket, coordinator| async move {
                    let _guard = RecoveryTaskGuard {
                        coordinator,
                        account_id: restoration_account.clone(),
                        ticket,
                    };
                    let publish_account = restoration_account.clone();
                    let publication_ticket = first_coordinator.spawn(
                        restoration_account.clone(),
                        move |next, coordinator| async move {
                            let _guard = RecoveryTaskGuard {
                                coordinator,
                                account_id: publish_account.clone(),
                                ticket: next,
                            };
                            publication.set(true);
                        },
                    );
                    assert!(first_coordinator.is_current(&restoration_account, publication_ticket));
                    // Replacing restoration cancels it; its Drop guard must leave this ticket intact.
                });
            assert!(coordinator.is_current(&account, restoration));
            drain(context);
            assert!(publication_ran.get());
            assert!(!coordinator.is_current(&account, restoration));
        });
    }

    #[test]
    fn different_accounts_keep_independent_tasks() {
        in_context(|context| {
            let coordinator = RecoveryCoordinator::default();
            let first = account("independent-a");
            let second = account("independent-b");
            let ran = Rc::new(Cell::new(0));
            for id in [first.clone(), second.clone()] {
                let ran = ran.clone();
                coordinator.spawn(id.clone(), move |ticket, coordinator| async move {
                    let _guard = RecoveryTaskGuard {
                        coordinator,
                        account_id: id.clone(),
                        ticket,
                    };
                    ran.set(ran.get() + 1);
                    glib::timeout_future(std::time::Duration::from_millis(2)).await;
                });
            }
            assert!(coordinator.is_current(&first, RecoveryTicket(1)));
            assert!(coordinator.is_current(&second, RecoveryTicket(2)));
            drain(context);
            assert_eq!(ran.get(), 2);
            assert!(!coordinator.is_current(&first, RecoveryTicket(1)));
            assert!(!coordinator.is_current(&second, RecoveryTicket(2)));
        });
    }
}
