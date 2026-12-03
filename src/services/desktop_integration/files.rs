//! Read-only root publication, separate from the path-free Desktop1 snapshot.
use super::Shared;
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
