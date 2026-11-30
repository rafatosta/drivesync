//! Projects existing per-item waits into duplicate-name presentation, without remote queries.
use crate::ui::dashboard::sync::duplicate_names::{
    DuplicateFile, DuplicateOccurrence, RenameDialog,
};
use adw::{gtk, prelude::*};
use drivesync_engine::{
    SynchronizationIssueKind, SynchronizationPending, SynchronizationProjectionIssue,
};
use gettextrs::gettext;
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

pub(super) fn is_duplicate(kind: SynchronizationIssueKind) -> bool {
    kind == SynchronizationIssueKind::Unsupported(Some(
        SynchronizationProjectionIssue::NameCollision,
    ))
}

pub(super) fn occurrences(pending: &[SynchronizationPending]) -> Vec<DuplicateOccurrence> {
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

pub(super) fn build(occurrences: Vec<DuplicateOccurrence>) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title(gettext("Duplicate names"))
        .build();
    group.set_widget_name("duplicate-name-problems");
    let dialogs: Rc<RefCell<Vec<Rc<RenameDialog>>>> = Rc::default();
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
            let row = row.downgrade();
            let dialogs = dialogs.clone();
            move |_| {
                if let Some(row) = row.upgrade() {
                    if let Some(dialog) = dialogs.borrow().iter().find(|dialog| {
                        dialog.dialog.root().is_some()
                            && dialog
                                .request()
                                .is_some_and(|request| request.occurrence_id == occurrence.id)
                    }) {
                        dialog.dialog.present(Some(&row));
                        return;
                    }
                    let component = RenameDialog::new(occurrence.clone());
                    dialogs
                        .borrow_mut()
                        .retain(|dialog| dialog.dialog.root().is_some());
                    dialogs.borrow_mut().push(component.clone());
                    component.dialog.present(Some(&row));
                }
            }
        });
        group.add(&row);
    }
    group.connect_unrealize(move |_| {
        for dialog in dialogs.borrow_mut().drain(..) {
            if dialog.dialog.root().is_some() {
                dialog.dialog.close();
            }
        }
    });
    group
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "Requires an isolated GTK display"]
    fn duplicate_problem_rows_open_their_own_occurrence() {
        adw::init().unwrap();
        gtk::Settings::default()
            .unwrap()
            .set_gtk_enable_animations(false);
        let rows = ["first.txt", "second.txt"].map(|name| DuplicateOccurrence {
            id: name.into(),
            name: name.into(),
            folder: Some("folder".into()),
            complete: false,
            files: vec![DuplicateFile {
                id: format!("{name}:file"),
                name: name.into(),
                size: None,
                modified_millis: None,
            }],
        });
        let group = build(rows.into());
        let window = adw::Window::builder()
            .default_width(700)
            .default_height(900)
            .content(&group)
            .build();
        window.present();
        fn collect(widget: &gtk::Widget, rows: &mut Vec<adw::ActionRow>) {
            if let Ok(row) = widget.clone().downcast::<adw::ActionRow>() {
                rows.push(row);
            }
            let mut child = widget.first_child();
            while let Some(current) = child {
                collect(&current, rows);
                child = current.next_sibling();
            }
        }
        fn resolve(widget: &gtk::Widget) -> Option<gtk::Button> {
            if widget.widget_name() == "duplicate-name-resolve" {
                return widget.clone().downcast().ok();
            }
            let mut child = widget.first_child();
            while let Some(current) = child {
                if let Some(button) = resolve(&current) {
                    return Some(button);
                }
                child = current.next_sibling();
            }
            None
        }
        let mut rows = Vec::new();
        collect(group.upcast_ref(), &mut rows);
        assert_eq!(rows.len(), 2);
        for row in rows {
            resolve(row.upcast_ref()).unwrap().emit_clicked();
            gtk::glib::MainContext::default().block_on(gtk::glib::timeout_future(
                std::time::Duration::from_millis(100),
            ));
            let dialog = window
                .visible_dialog()
                .expect("Resolve must present the native dialog");
            let mut files = Vec::new();
            collect(dialog.upcast_ref(), &mut files);
            assert!(
                files.iter().any(|file| file.title() == row.title()),
                "dialog must show the selected occurrence"
            );
            dialog.close();
            gtk::glib::MainContext::default().block_on(gtk::glib::timeout_future(
                std::time::Duration::from_millis(50),
            ));
        }
        window.close();
    }
    #[test]
    fn presentation_groups_known_paths_but_never_joins_unknown_parents() {
        use drivesync_engine::{
            models::{DateTime, RemoteId},
            SynchronizationIssue, SynchronizationItem,
        };
        let pending = |id: &str, path: Option<&str>| SynchronizationPending {
            item: SynchronizationItem {
                item_id: None,
                remote_id: Some(RemoteId(id.into())),
                local_path: path.map(Into::into),
                display_name: Some("duplicate.txt".into()),
            },
            issue: SynchronizationIssue {
                kind: SynchronizationIssueKind::Unsupported(Some(
                    SynchronizationProjectionIssue::NameCollision,
                )),
                retryable: false,
            },
            since: DateTime { unix_millis: 0 },
            missing: vec![],
        };
        let rows = occurrences(&[
            pending("a", Some("one/duplicate.txt")),
            pending("b", Some("one/duplicate.txt")),
            pending("c", Some("two/duplicate.txt")),
            pending("d", None),
            pending("e", None),
        ]);
        assert_eq!(rows.len(), 4);
        assert_eq!(
            rows.iter()
                .find(|row| row.folder.as_deref() == Some("one"))
                .unwrap()
                .files
                .len(),
            2
        );
        assert!(rows
            .iter()
            .all(|row| !row.complete && row.files.iter().all(|file| file.size.is_none())));
    }
}
