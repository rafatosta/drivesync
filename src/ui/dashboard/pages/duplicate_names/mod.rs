//! Projects existing per-item waits into duplicate-name presentation, without remote queries.
mod rename;
use adw::{gtk, prelude::*};
use drivesync_engine::{
    SynchronizationIssueKind, SynchronizationPending, SynchronizationProjectionIssue,
};
use gettextrs::gettext;
use rename::{DuplicateFile, DuplicateOccurrence, RenamePage};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

pub(in crate::ui::dashboard) fn is_duplicate(kind: SynchronizationIssueKind) -> bool {
    kind == SynchronizationIssueKind::Unsupported(Some(
        SynchronizationProjectionIssue::NameCollision,
    ))
}

pub(in crate::ui::dashboard) fn occurrences(
    pending: &[SynchronizationPending],
) -> Vec<DuplicateOccurrence> {
    let mut groups: BTreeMap<String, DuplicateOccurrence> = BTreeMap::new();
    for (index, pending) in pending
        .iter()
        .enumerate()
        .filter(|(_, pending)| is_duplicate(pending.issue.kind))
    {
        let item = &pending.item;
        let name = item
            .local_path
            .as_ref()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .or_else(|| item.display_name.clone())
            .unwrap_or_else(|| gettext("Unidentified item"));
        let folder = item
            .local_path
            .as_ref()
            .and_then(|path| path.parent())
            .map(|path| path.to_string_lossy().into_owned());
        // Equal display names alone cannot establish that two items have the same parent.
        let key = item
            .local_path
            .as_ref()
            .map(|path| format!("path:{path:?}"))
            .unwrap_or_else(|| format!("unlocated:{index}"));
        let id = item
            .remote_id
            .as_ref()
            .map(|id| format!("remote:{}", id.0))
            .or_else(|| item.item_id.as_ref().map(|id| format!("item:{}", id.0)))
            .unwrap_or_else(|| format!("published:{index}"));
        let group = groups
            .entry(key.clone())
            .or_insert_with(|| DuplicateOccurrence {
                id: key,
                name: name.clone(),
                folder,
                files: Vec::new(),
                complete: false,
            });
        if !group.files.iter().any(|file| file.id == id) {
            group.files.push(DuplicateFile {
                id,
                name,
                size: None,
                modified_millis: None,
            });
        }
    }
    groups.into_values().collect()
}

pub(in crate::ui::dashboard) fn build(
    occurrences: Vec<DuplicateOccurrence>,
    navigation: &adw::NavigationView,
) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title(gettext("Duplicate names"))
        .build();
    group.set_widget_name("duplicate-name-problems");
    let pages: Rc<RefCell<Vec<Rc<RenamePage>>>> = Rc::default();
    for occurrence in occurrences {
        let subtitle = if occurrence.files.len() > 1 {
            gettext("Multiple files use the same name · {count} identified files")
                .replace("{count}", &occurrence.files.len().to_string())
        } else {
            gettext("Multiple files use the same name")
        };
        let row = adw::ActionRow::builder()
            .title(&occurrence.name)
            .subtitle(subtitle)
            .use_markup(false)
            .build();
        row.set_tooltip_text(occurrence.folder.as_deref());
        let icon = gtk::Image::from_icon_name("edit-copy-symbolic");
        icon.add_css_class("warning");
        row.add_prefix(&icon);
        let resolve = gtk::Button::with_label(&gettext("Resolve"));
        resolve.add_css_class("suggested-action");
        resolve.set_valign(gtk::Align::Center);
        resolve.set_widget_name("duplicate-name-resolve");
        row.add_suffix(&resolve);
        resolve.connect_clicked({
            let navigation = navigation.downgrade();
            let pages = pages.clone();
            move |_| {
                if let Some(navigation) = navigation.upgrade() {
                    let component = RenamePage::new(occurrence.clone(), &navigation);
                    pages
                        .borrow_mut()
                        .retain(|component| component.page.parent().is_some());
                    pages.borrow_mut().push(component.clone());
                    navigation.push(&component.page);
                }
            }
        });
        group.add(&row);
    }
    group
}

#[cfg(test)]
mod tests;
