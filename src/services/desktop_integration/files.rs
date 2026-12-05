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
pub(super) type Roots = Rc<RefCell<(u64, Vec<String>)>>;

thread_local! {
    static CONFIGURED: RefCell<BTreeMap<AccountId, String>> = const { RefCell::new(BTreeMap::new()) };
    static LISTENER: RefCell<Weak<RefCell<Shared>>> = const { RefCell::new(Weak::new()) };
}

pub(super) fn empty() -> Roots {
    Rc::new(RefCell::new((1, Vec::new())))
}

/// Called on the application main context after a saved configuration is restored or changed.
pub(crate) fn configured(id: &AccountId, path: Option<&Path>) {
    CONFIGURED.with(|roots| {
        let mut roots = roots.borrow_mut();
        roots.remove(id);
        if let Some(path) = path.filter(|path| path.is_absolute()) {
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
    let mut current = roots.borrow_mut();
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
        if let Some(parameters) = replace(&self.roots, paths) {
            if let Some(dbus) = &self.dbus {
                dbus.emit_roots(&parameters);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        use drivesync_engine::{models::ContentAvailability, sync_view::Unit, ListAccountsRequest};
        let mut states: Vec<(String, String, String, f64)> = Vec::new();
        if let Ok(accounts) = engine
            .list_accounts(ListAccountsRequest { provider: None })
            .await
        {
            for account in accounts.accounts {
                let Ok(Some(catalog)) =
                    engine.item_synchronization_states(account.id.clone()).await
                else {
                    continue;
                };
                let root = engine
                    .account_synchronization_view(&account.id)
                    .and_then(|view| view.root.clone());
                let configured = CONFIGURED.with(|roots| roots.borrow().get(&account.id).cloned());
                let Some(configured) = configured else {
                    continue;
                };
                for item in catalog.items {
                    let Some(relative) = &item.item.local_path else {
                        continue;
                    };
                    let absolute = std::path::Path::new(&configured).join(relative);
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
                        .and_then(|action| {
                            action.progress.quantities.iter().find(|quantity| {
                                quantity.unit == Unit::BytesReceived
                                    && quantity.total.is_some_and(|total| total > 0)
                            })
                        })
                        .map_or(-1.0, |quantity| {
                            (quantity.processed as f64 / quantity.total.unwrap() as f64)
                                .clamp(0.0, 1.0)
                        });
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
        invocation.return_value(Some(&(states,).to_variant()));
    });
}
