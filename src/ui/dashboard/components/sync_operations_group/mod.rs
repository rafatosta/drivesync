//! Incremental presentation of the current file operation.
mod row;

use crate::ui::dashboard::presentation::operations::{Operation, OperationData, OperationId};
use adw::{gtk, prelude::*};
use gettextrs::gettext;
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
pub(in crate::ui::dashboard) struct SyncOperationsGroup {
    pub(in crate::ui::dashboard) widget: adw::PreferencesGroup,
    list: gtk::ListBox,
    state: gtk::Label,
    current: Rc<RefCell<Option<(OperationId, SyncOperationRow)>>>,
}
impl SyncOperationsGroup {
    pub(in crate::ui::dashboard) fn new() -> Self {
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
    /// Display only the first supplied operation; an empty snapshot clears the row.
    /// The caller owns selection and ordering; matching identities reuse the row.
    pub(in crate::ui::dashboard) fn update(&self, data: Vec<Operation>) {
        let mut current = self.current.borrow_mut();
        present(
            &self.list,
            &self.state,
            &mut current,
            data.into_iter().next().map(|item| (item.id, item.data)),
        );
    }
    pub(in crate::ui::dashboard) fn clear(&self) {
        self.update(Vec::new());
    }
    #[cfg(test)]
    pub(in crate::ui::dashboard) fn contains_item(&self, name: &str) -> bool {
        self.current
            .borrow()
            .as_ref()
            .is_some_and(|(_, row)| row.item_text() == name)
    }
}

#[cfg(test)]
mod tests;
