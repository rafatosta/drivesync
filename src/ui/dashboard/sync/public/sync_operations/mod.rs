//! Incremental presentation of the current file operation.
pub(crate) mod presentation;
mod row;

use adw::{gtk, prelude::*};
use gettextrs::gettext;
use presentation::{Operation, OperationData, OperationId};
pub(in crate::ui::dashboard) use row::SyncOperationRow;
use std::{cell::RefCell, rc::Rc};

fn present<K: Eq>(
    list: &gtk::ListBox,
    state: &gtk::Label,
    current: &mut Option<(K, SyncOperationRow)>,
    data: Option<(K, OperationData)>,
) {
    let Some((id, data)) = data else {
        if let Some((_, row)) = current.take() {
            list.remove(&row.widget);
        }
        list.set_visible(false);
        state.set_visible(true);
        state.set_label(&gettext("No operations at the moment."));
        return;
    };
    let same = current
        .as_ref()
        .is_some_and(|(current_id, _)| current_id == &id);
    if same {
        if let Some((_, row)) = current.as_ref() {
            row.update(&data);
        }
    } else {
        if let Some((_, row)) = current.take() {
            list.remove(&row.widget);
        }
        let row = SyncOperationRow::new();
        row.update(&data);
        list.insert(&row.widget, 0);
        *current = Some((id, row));
    }
    list.set_visible(true);
    state.set_visible(false);
}

/// A demand-driven presentation of one current operation.
#[derive(Clone)]
pub(crate) struct SyncOperationsList {
    pub widget: adw::PreferencesGroup,
    list: gtk::ListBox,
    state: gtk::Label,
    current: Rc<RefCell<Option<(OperationId, SyncOperationRow)>>>,
}
impl SyncOperationsList {
    pub fn new() -> Self {
        let widget = adw::PreferencesGroup::builder()
            .title(gettext("Synchronization operations"))
            .build();
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list"])
            .visible(false)
            .build();
        let state = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .label(gettext("No operations at the moment."))
            .css_classes(["dim-label"])
            .build();
        widget.add(&list);
        widget.add(&state);
        Self {
            widget,
            list,
            state,
            current: Rc::default(),
        }
    }
    pub fn update(&self, data: Vec<Operation>) {
        let mut current = self.current.borrow_mut();
        present(
            &self.list,
            &self.state,
            &mut current,
            data.into_iter().next().map(|item| (item.id, item.data)),
        );
    }
    pub fn clear(&self) {
        self.update(Vec::new());
    }
    #[cfg(test)]
    pub fn contains_item(&self, name: &str) -> bool {
        self.current
            .borrow()
            .as_ref()
            .is_some_and(|(_, row)| row.item_text() == name)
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
    fn only_the_first_operation_is_presented_and_empty_state_is_explicit() {
        adw::init().unwrap();
        let group = SyncOperationsList::new();
        assert!(group.widget.is_visible());
        assert!(group.state.is_visible());
        assert!(!group.list.is_visible());
        let mut current = None;
        present(
            &group.list,
            &group.state,
            &mut current,
            Some(('a', item("first"))),
        );
        assert!(group.list.is_visible());
        assert!(!group.state.is_visible());
        assert!(group.list.first_child().is_some());
        assert_eq!(current.as_ref().unwrap().1.item_text(), "first");
        present(
            &group.list,
            &group.state,
            &mut current,
            Some(('a', item("changed"))),
        );
        assert!(group.list.first_child().is_some());
        assert_eq!(current.as_ref().unwrap().1.item_text(), "changed");
        present(
            &group.list,
            &group.state,
            &mut current,
            Some(('b', item("second"))),
        );
        assert!(group.list.first_child().is_some());
        assert_eq!(current.as_ref().unwrap().1.item_text(), "second");
        present(&group.list, &group.state, &mut current, None);
        assert!(group.list.first_child().is_none());
        assert!(!group.list.is_visible());
        assert!(group.state.is_visible());
        assert_eq!(group.state.label(), gettext("No operations at the moment."));
        assert!(group.widget.is_visible());
    }
}
