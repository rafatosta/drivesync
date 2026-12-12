//! Read-only root publication, separate from the path-free Desktop1 snapshot.
use super::Shared;
use adw::gtk::gio;
use adw::{gtk::glib, prelude::*};
use drivesync_engine::AccountId;
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    path::Path,
    rc::{Rc, Weak},
};

pub(super) const PATH: &str = "/com/rtosta/DriveSync/Files";
pub(super) const INTERFACE: &str = "com.rtosta.DriveSync.Files1";
pub(super) const XML: &str = include_str!("files.xml");
pub(super) struct RootSnapshot {
    pub(super) paths: (u64, Vec<String>),
    pub(super) states: (u64, BTreeMap<String, String>),
}
pub(super) type Roots = Rc<RefCell<RootSnapshot>>;

thread_local! {
    static CONFIGURED: RefCell<BTreeMap<AccountId, String>> = const { RefCell::new(BTreeMap::new()) };
    static LISTENER: RefCell<Weak<RefCell<Shared>>> = const { RefCell::new(Weak::new()) };
}

pub(super) fn empty() -> Roots {
    Rc::new(RefCell::new(RootSnapshot {
        paths: (1, Vec::new()),
        states: (1, BTreeMap::new()),
    }))
}

/// Called on the application main context after a saved configuration is restored or changed.
pub(crate) fn configured(id: &AccountId, path: Option<&Path>) {
    CONFIGURED.with(|roots| {
        let mut roots = roots.borrow_mut();
        roots.remove(id);
        if let Some(path) = path.and_then(crate::services::local_folder::validated_native_path) {
            if let Some(value) = path.to_str().filter(|value| !value.contains('\0')) {
                roots.insert(id.clone(), value.to_owned());
            }
        }
    });
    LISTENER.with(|listener| {
        if let Some(shared) = listener.borrow().upgrade() {
            shared.borrow_mut().publish_roots();
        }
    });
}

pub(super) fn attach(shared: &Rc<RefCell<Shared>>) {
    LISTENER.with(|listener| *listener.borrow_mut() = Rc::downgrade(shared));
    shared.borrow_mut().publish_roots();
}

fn replace(roots: &Roots, paths: Vec<String>) -> Option<glib::Variant> {
    let mut snapshot = roots.borrow_mut();
    let current = &mut snapshot.paths;
    if current.1 == paths {
        return None;
    }
    current.0 = current.0.saturating_add(1);
    current.1 = paths;
    Some(current.to_variant())
}

impl Shared {
    pub(super) fn publish_roots(&self) {
        if self.stopped {
            return;
        }
        let paths = if self.details_shared {
            CONFIGURED.with(|roots| {
                roots
                    .borrow()
                    .iter()
                    .filter(|(id, _)| self.view.accounts.contains_key(*id))
                    .map(|(_, path)| path.clone())
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect()
            })
        } else {
            Vec::new()
        };
        let states = CONFIGURED.with(|configured| {
            let mut states = BTreeMap::new();
            if self.details_shared {
                for (id, path) in configured.borrow().iter() {
                    if let Some(view) = self.view.accounts.get(id) {
                        let state = root_state(view);
                        states
                            .entry(path.clone())
                            .and_modify(|old: &mut String| {
                                if state_priority(state) > state_priority(old) {
                                    *old = state.into();
                                }
                            })
                            .or_insert_with(|| state.into());
                    }
                }
            }
            states
        });
        let changed = {
            let mut roots = self.roots.borrow_mut();
            if roots.states.1 == states {
                None
            } else {
                roots.states.0 = roots.states.0.saturating_add(1);
                roots.states.1 = states;
                Some(roots.states.to_variant())
            }
        };
        if let (Some(parameters), Some(dbus)) = (changed, &self.dbus) {
            dbus.emit_root_states(&parameters);
        }
        if let Some(parameters) = replace(&self.roots, paths) {
            if let Some(dbus) = &self.dbus {
                dbus.emit_roots(&parameters);
            }
        }
    }
}

fn transfer_fraction(progress: &drivesync_engine::sync_view::Progress) -> f64 {
    use drivesync_engine::sync_view::Unit;
    [
        Unit::BytesConfirmed,
        Unit::BytesReceived,
        Unit::BytesSubmitted,
    ]
    .into_iter()
    .find_map(|unit| {
        progress
            .quantities
            .iter()
            .find(|quantity| quantity.unit == unit && quantity.total.is_some_and(|total| total > 0))
    })
    .map_or(-1.0, |quantity| {
        (quantity.processed as f64 / quantity.total.unwrap() as f64).clamp(0.0, 1.0)
    })
}

fn native_item_path(root: &Path, relative: &Path) -> Option<std::path::PathBuf> {
    if relative.is_absolute()
        || relative
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
    {
        return None;
    }
    crate::services::local_folder::validated_native_path(&root.join(relative))
}

fn root_state(view: &drivesync_engine::sync_view::AccountView) -> &'static str {
    use crate::services::sync_health::{self, SyncHealth};
    match sync_health::account(view) {
        SyncHealth::NeedsAttention => "attention",
        SyncHealth::Pending => "pending",
        SyncHealth::Healthy | SyncHealth::Checking
            if view.actions().iter().any(|action| {
                action.state == drivesync_engine::sync_view::ActivityState::Running
                    && matches!(
                        action.kind.key(),
                        "sync.download"
                            | "sync.upload"
                            | "sync.create-folder"
                            | "sync.move"
                            | "sync.rename"
                            | "sync.trash"
                            | "sync.project-shortcut"
                    )
            }) =>
        {
            "syncing"
        }
        SyncHealth::Healthy => "synced",
        _ => "checking",
    }
}

fn state_priority(state: &str) -> u8 {
    match state {
        "attention" => 4,
        "pending" => 3,
        "checking" => 2,
        "syncing" => 1,
        _ => 0,
    }
}

pub(super) fn open_root(
    parameters: &glib::Variant,
    roots: &Roots,
    invocation: gio::DBusMethodInvocation,
) {
    let Some((path, action)) = parameters.get::<(String, String)>() else {
        invocation.return_dbus_error(
            "org.freedesktop.DBus.Error.InvalidArgs",
            "Expected root and action",
        );
        return;
    };
    let id = CONFIGURED.with(|configured| {
        configured
            .borrow()
            .iter()
            .find(|(_, value)| **value == path)
            .map(|(id, _)| id.clone())
    });
    if !file_details_shared()
        || !roots.borrow().paths.1.contains(&path)
        || !matches!(action.as_str(), "open" | "problems")
        || id.is_none()
    {
        invocation.return_dbus_error(
            "org.freedesktop.DBus.Error.InvalidArgs",
            "Unknown root or action",
        );
        return;
    }
    let Some(app) = gio::Application::default().filter(|app| app.has_action("files-root")) else {
        invocation.return_dbus_error("com.rtosta.DriveSync.Unavailable", "Window unavailable");
        return;
    };
    app.activate_action("files-root", Some(&(id.unwrap().0, action).to_variant()));
    app.activate();
    invocation.return_value(Some(&().to_variant()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_transfer_progress_preserves_download_and_upload_measurements() {
        use drivesync_engine::sync_view::{Coverage, Progress, Quantity, Unit};
        for unit in [
            Unit::BytesReceived,
            Unit::BytesSubmitted,
            Unit::BytesConfirmed,
        ] {
            let mut progress = Progress {
                coverage: Coverage::Determined,
                primary: None,
                quantities: vec![Quantity {
                    unit,
                    processed: 25,
                    total: Some(100),
                }],
            };
            assert_eq!(transfer_fraction(&progress), 0.25);
            progress.quantities[0].processed = 200;
            assert_eq!(transfer_fraction(&progress), 1.0);
            progress.quantities[0].total = Some(0);
            assert_eq!(transfer_fraction(&progress), -1.0);
            progress.quantities[0].total = None;
            assert_eq!(transfer_fraction(&progress), -1.0);
        }
    }

    #[test]
    fn item_paths_use_only_native_roots_and_cannot_escape() {
        assert_eq!(
            native_item_path(Path::new("/home/user/Drive"), Path::new("nested/file.txt")),
            Some("/home/user/Drive/nested/file.txt".into())
        );
        for relative in ["/etc/passwd", "../outside", "nested/../../outside"] {
            assert!(native_item_path(Path::new("/home/user/Drive"), Path::new(relative)).is_none());
        }
        assert!(
            native_item_path(Path::new("/run/flatpak/doc/grant/Drive"), Path::new("file"))
                .is_none()
        );
    }

    #[test]
    fn configured_roots_reject_sandbox_and_invalid_paths() {
        let id = AccountId("files-path-test".into());
        configured(&id, Some(Path::new("/home/user/Drive")));
        assert_eq!(
            CONFIGURED.with(|roots| roots.borrow().get(&id).cloned()),
            Some("/home/user/Drive".into())
        );
        for invalid in [
            "/run/flatpak/doc/grant/Drive",
            "relative",
            "/tmp/../outside",
        ] {
            configured(&id, Some(Path::new(invalid)));
            assert!(CONFIGURED.with(|roots| !roots.borrow().contains_key(&id)));
        }
    }

    #[test]
    fn revisions_change_only_with_root_set() {
        let roots = empty();
        assert!(replace(&roots, Vec::new()).is_none());
        let paths = vec!["/tmp/Drive".to_owned()];
        let value = replace(&roots, paths.clone()).unwrap();
        assert_eq!(value.get::<(u64, Vec<String>)>(), Some((2, paths.clone())));
        assert!(replace(&roots, paths).is_none());
        assert_eq!(
            replace(&roots, Vec::new())
                .unwrap()
                .get::<(u64, Vec<String>)>(),
            Some((3, Vec::new()))
        );
    }
}

thread_local! {
    static ENGINE: RefCell<Option<drivesync_engine::Engine>> = const { RefCell::new(None) };
}

pub(super) fn attach_engine(engine: drivesync_engine::Engine) {
    ENGINE.with(|slot| *slot.borrow_mut() = Some(engine));
}
pub(super) fn detach_engine() {
    ENGINE.with(|slot| slot.borrow_mut().take());
}

fn file_details_shared() -> bool {
    LISTENER.with(|listener| {
        listener.borrow().upgrade().is_some_and(|shared| {
            let shared = shared.borrow();
            shared.details_shared && !shared.stopped
        })
    })
}

/// Caller-supplied paths bound the response; collection stays entirely inside the Engine.
pub(super) fn file_states(parameters: &glib::Variant, invocation: gio::DBusMethodInvocation) {
    if !file_details_shared() {
        let states: Vec<(String, String, String, f64)> = Vec::new();
        invocation.return_value(Some(&(states,).to_variant()));
        return;
    }
    let Some((paths,)) = parameters
        .get::<(Vec<String>,)>()
        .filter(|(paths,)| paths.len() <= 256)
    else {
        invocation.return_dbus_error(
            "org.freedesktop.DBus.Error.InvalidArgs",
            "At most 256 paths are accepted",
        );
        return;
    };
    let Some(engine) = ENGINE.with(|slot| slot.borrow().clone()) else {
        invocation.return_dbus_error("com.rtosta.DriveSync.Unavailable", "Engine unavailable");
        return;
    };
    glib::spawn_future_local(async move {
        use drivesync_engine::{models::ContentAvailability, ListAccountsRequest};
        let mut states: Vec<(String, String, String, f64)> = Vec::new();
        if let Ok(accounts) = engine
            .list_accounts(ListAccountsRequest { provider: None })
            .await
        {
            for account in accounts.accounts {
                let configured = CONFIGURED.with(|roots| roots.borrow().get(&account.id).cloned());
                let Some(configured) = configured else {
                    continue;
                };
                let Ok(Some(catalog)) =
                    engine.item_synchronization_states(account.id.clone()).await
                else {
                    continue;
                };
                let root = engine
                    .account_synchronization_view(&account.id)
                    .and_then(|view| view.root.clone());
                if !CONFIGURED.with(|roots| roots.borrow().get(&account.id) == Some(&configured)) {
                    continue;
                }
                for item in catalog.items {
                    let Some(relative) = &item.item.local_path else {
                        continue;
                    };
                    let Some(absolute) = native_item_path(Path::new(&configured), relative) else {
                        continue;
                    };
                    let Some(path) = absolute
                        .to_str()
                        .filter(|path| paths.iter().any(|requested| requested == path))
                    else {
                        continue;
                    };
                    let progress = root
                        .as_ref()
                        .and_then(|root| {
                            root.actions.iter().find(|action| {
                                action
                                    .item
                                    .as_ref()
                                    .is_some_and(|active| active.item_id == item.item.item_id)
                            })
                        })
                        .map_or(-1.0, |action| transfer_fraction(&action.progress));
                    let availability = match item.availability {
                        ContentAvailability::Local => "local",
                        ContentAvailability::RemoteOnly => "remote-only",
                        ContentAvailability::Unknown => "unknown",
                        ContentAvailability::NotApplicable => "not-applicable",
                    };
                    states.push((
                        path.into(),
                        item.state.key().into(),
                        availability.into(),
                        progress,
                    ));
                }
            }
        }
        // Sharing can be revoked while the Engine query is suspended.
        if !file_details_shared() {
            states.clear();
        }
        states.retain(|(path, _, _, _)| {
            CONFIGURED.with(|roots| {
                roots
                    .borrow()
                    .values()
                    .any(|root| Path::new(path).starts_with(root))
            })
        });
        invocation.return_value(Some(&(states,).to_variant()));
    });
}
