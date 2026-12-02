//! Incremental presentation of current file operations.
pub(crate) mod presentation;
mod row;

use adw::{gtk, prelude::*};
use gettextrs::gettext;
use presentation::{Operation, OperationData, OperationId};
use row::SyncOperationRow;
use std::hash::Hash;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
};

fn reconcile<K: Eq + Hash + Clone>(
    group: &adw::PreferencesGroup,
    list: &gtk::ListBox,
    rows: &mut HashMap<K, SyncOperationRow>,
    data: impl IntoIterator<Item = (K, OperationData)>,
) {
    let data: Vec<_> = data.into_iter().collect();
    let present: HashSet<_> = data.iter().map(|(id, _)| id.clone()).collect();
    rows.retain(|id, row| {
        if present.contains(id) {
            true
        } else {
            list.remove(&row.widget);
            false
        }
    });
    for (id, item) in &data {
        let row = rows.entry(id.clone()).or_insert_with(|| {
            let row = SyncOperationRow::new();
            list.append(&row.widget);
            row
        });
        row.update(item);
    }
    group.set_visible(!rows.is_empty());
}

/// A demand-driven list, independent from its account or global owner.
#[derive(Clone)]
pub(crate) struct SyncOperationsList {
    pub widget: adw::PreferencesGroup,
    list: gtk::ListBox,
    rows: Rc<RefCell<HashMap<OperationId, SyncOperationRow>>>,
}
impl SyncOperationsList {
    pub fn new() -> Self {
        let widget = adw::PreferencesGroup::builder()
            .title(gettext("Synchronization operations"))
            .build();
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list"])
            .build();
        widget.add(&list);
        widget.set_visible(false);
        Self {
            widget,
            list,
            rows: Rc::default(),
        }
    }
    pub fn update(&self, data: Vec<Operation>) {
        let mut rows = self.rows.borrow_mut();
        reconcile(
            &self.widget,
            &self.list,
            &mut rows,
            data.into_iter().map(|item| (item.id, item.data)),
        );
    }
    pub fn clear(&self) {
        self.update(Vec::new());
    }
    #[cfg(test)]
    pub fn contains_item(&self, name: &str) -> bool {
        self.rows
            .borrow()
            .values()
            .any(|row| row.item_text() == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str) -> OperationData {
        OperationData {
            item: name.into(),
            description: "Downloading file".into(),
            icon: "folder-download-symbolic",
            fraction: None,
            measurement: String::new(),
            percent: String::new(),
            transfer_active: false,
            speed: String::new(),
            detail: "Collecting information".into(),
        }
    }

    #[test]
    #[ignore = "requires an isolated GTK display"]
    fn reconciliation_keeps_rows_order_and_account_scopes() {
        adw::init().unwrap();
        let group = SyncOperationsList::new();
        assert!(!group.widget.is_visible());
        group.clear();
        assert!(!group.widget.is_visible());
        let list = &group.list;
        let mut rows = HashMap::new();
        reconcile(
            &group.widget,
            list,
            &mut rows,
            [(('a', 1), item("same")), (('b', 1), item("same"))],
        );
        assert!(group.widget.is_visible());
        let window = gtk::Window::builder()
            .child(&group.widget)
            .default_width(420)
            .build();
        window.present();
        while gtk::glib::MainContext::default().iteration(false) {}
        for theme in [adw::ColorScheme::ForceLight, adw::ColorScheme::ForceDark] {
            adw::StyleManager::default().set_color_scheme(theme);
            while gtk::glib::MainContext::default().iteration(false) {}
            assert!(group.widget.is_mapped());
            assert!(rows.values().all(|row| row.widget.is_mapped()));
        }
        let first = rows[&('a', 1)].widget.clone();
        let second = rows[&('b', 1)].widget.clone();
        assert_eq!(first.index(), 0);
        assert_eq!(second.index(), 1);
        reconcile(
            &group.widget,
            list,
            &mut rows,
            [
                (('b', 1), item("same")),
                (('a', 1), item("changed")),
                (('a', 2), item("same")),
            ],
        );
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[&('a', 1)].widget, first);
        assert_eq!(first.index(), 0);
        assert_eq!(second.index(), 1);
        assert_eq!(rows[&('a', 2)].widget.index(), 2);
        reconcile(
            &group.widget,
            list,
            &mut rows,
            [(('a', 2), item("same")), (('a', 2), item("same"))],
        );
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[&('a', 2)].widget.index(), 0);
        reconcile(&group.widget, list, &mut rows, []);
        assert!(rows.is_empty());
        assert!(!group.widget.is_visible());
        window.close();
    }
}
