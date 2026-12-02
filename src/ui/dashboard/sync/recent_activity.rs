//! Read-only presentation of the selected account's active and confirmed operations.
use super::public::{operations_adapter, SyncOperationRow};
use adw::{gtk, prelude::*};
use drivesync_engine::{RecentActivity, RecentActivityKind};
use gettextrs::{gettext, ngettext};
use std::{cell::RefCell, rc::Rc};

enum Row {
    Operation(operations_adapter::OperationId, SyncOperationRow),
    Activity(RecentActivity, adw::ActionRow),
}

impl Row {
    fn widget(&self) -> &gtk::ListBoxRow {
        match self {
            Self::Operation(_, row) => &row.widget,
            Self::Activity(_, row) => row.upcast_ref(),
        }
    }
}

#[derive(Clone)]
pub(in crate::ui::dashboard) struct RecentActivityList {
    pub widget: adw::PreferencesGroup,
    list: gtk::ListBox,
    state: gtk::Label,
    rows: Rc<RefCell<Vec<Row>>>,
}

impl RecentActivityList {
    pub fn new() -> Self {
        let widget = adw::PreferencesGroup::builder()
            .title(gettext("Recent activity"))
            .visible(false)
            .build();
        widget.set_widget_name("dashboard-recent-activity");
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list"])
            .build();
        let state = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .css_classes(["dim-label"])
            .build();
        widget.add(&list);
        widget.add(&state);
        Self {
            widget,
            list,
            state,
            rows: Rc::default(),
        }
    }

    pub fn clear(&self) {
        self.widget.set_visible(false);
        self.clear_rows();
    }

    pub fn use_sidebar_style(&self) {
        self.widget.set_title("");
        self.list.remove_css_class("boxed-list");
        self.list.add_css_class("navigation-sidebar");
    }

    fn clear_rows(&self) {
        self.rows.borrow_mut().clear();
        while let Some(row) = self.list.first_child() {
            self.list.remove(&row);
        }
    }

    pub fn show(
        &self,
        activities: Option<&[RecentActivity]>,
        operations: &[operations_adapter::Operation],
        now_ms: i64,
    ) {
        let mut rows = self.rows.borrow_mut();
        let mut previous = std::mem::take(&mut *rows);
        let mut current =
            Vec::with_capacity(operations.len() + activities.map_or(0, <[RecentActivity]>::len));
        for operation in operations {
            let row =
                take_operation(&mut previous, &operation.id).unwrap_or_else(SyncOperationRow::new);
            row.update(&operation.data);
            current.push(Row::Operation(operation.id.clone(), row));
        }
        for activity in activities.into_iter().flatten() {
            let row = take_activity(&mut previous, activity)
                .unwrap_or_else(|| activity_row(activity, now_ms));
            let subtitle = activity_row_subtitle(activity, now_ms);
            if row.subtitle().as_deref() != Some(subtitle.as_str()) {
                row.set_subtitle(&subtitle);
            }
            current.push(Row::Activity(activity.clone(), row));
        }
        for (index, row) in current.iter().enumerate() {
            let widget = row.widget();
            if widget.index() != index as i32 || widget.parent().is_none() {
                if widget.parent().is_some() {
                    self.list.remove(widget);
                }
                self.list.insert(widget, index as i32);
            }
        }
        for row in previous {
            self.list.remove(row.widget());
        }
        let empty = current.is_empty();
        *rows = current;
        self.list.set_visible(!empty);
        self.state.set_visible(empty);
        if empty {
            self.state.set_label(&gettext(if activities.is_some() {
                "No recent activity"
            } else {
                "Recent activity is unavailable."
            }));
        }
        self.widget.set_visible(true);
    }
}

fn take_operation(
    rows: &mut Vec<Row>,
    id: &operations_adapter::OperationId,
) -> Option<SyncOperationRow> {
    let position = rows
        .iter()
        .position(|row| matches!(row, Row::Operation(other, _) if other == id))?;
    match rows.remove(position) {
        Row::Operation(_, row) => Some(row),
        Row::Activity(..) => None,
    }
}

fn take_activity(rows: &mut Vec<Row>, activity: &RecentActivity) -> Option<adw::ActionRow> {
    let position = rows
        .iter()
        .position(|row| matches!(row, Row::Activity(entry, _) if entry == activity))?;
    match rows.remove(position) {
        Row::Activity(_, row) => Some(row),
        Row::Operation(..) => None,
    }
}

fn activity_row(activity: &RecentActivity, now_ms: i64) -> adw::ActionRow {
    use RecentActivityKind::*;
    let (icon, color) = match activity.kind {
        Upload => ("go-up-symbolic", "accent"),
        Download => ("go-down-symbolic", "success"),
        Update => ("view-refresh-symbolic", "accent"),
        Rename => ("document-edit-symbolic", "accent"),
        Move => ("folder-symbolic", "accent"),
        Trash => ("user-trash-symbolic", "dim-label"),
        CreateFolder => ("folder-new-symbolic", "accent"),
        ProjectShortcut => ("insert-link-symbolic", "accent"),
    };
    let row = adw::ActionRow::builder()
        .title_lines(1)
        .subtitle_lines(2)
        .build();
    row.set_use_markup(false);
    row.set_title(&activity.name);
    row.set_subtitle(&activity_row_subtitle(activity, now_ms));
    let operation = gtk::Image::from_icon_name(icon);
    operation.add_css_class(color);
    row.add_prefix(&operation);
    if let Some(size) = activity.size {
        let size = gtk::Label::new(Some(&gtk::glib::format_size(size)));
        size.add_css_class("dim-label");
        row.add_suffix(&size);
    }
    row
}

fn activity_row_subtitle(activity: &RecentActivity, now_ms: i64) -> String {
    let action = gettext(match activity.kind {
        RecentActivityKind::Upload => "Uploaded",
        RecentActivityKind::Download => "Downloaded",
        RecentActivityKind::Update => "Updated",
        RecentActivityKind::Rename => "Renamed",
        RecentActivityKind::Move => "Moved",
        RecentActivityKind::Trash => "Moved to trash",
        RecentActivityKind::CreateFolder => "Folder created",
        RecentActivityKind::ProjectShortcut => "Shortcut synchronized",
    });
    format!(
        "{action} • {}",
        relative_time(now_ms.saturating_sub(activity.confirmed_at.unix_millis))
    )
}

fn relative_time(elapsed_ms: i64) -> String {
    let minutes = elapsed_ms / 60_000;
    let (singular, plural, count) = match minutes {
        ..=0 => return gettext("Just now"),
        1..=59 => ("{count} minute ago", "{count} minutes ago", minutes),
        60..=1439 => ("{count} hour ago", "{count} hours ago", minutes / 60),
        _ => ("{count} day ago", "{count} days ago", minutes / 1440),
    };
    ngettext(singular, plural, u32::try_from(count).unwrap_or(u32::MAX))
        .replace("{count}", &count.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a GTK display"]
    fn rows_preserve_literal_names_and_clear_when_the_account_changes() {
        adw::init().unwrap();
        let history = RecentActivityList::new();
        let entry = RecentActivity {
            kind: RecentActivityKind::Upload,
            name: "<draft>&.docx".into(),
            size: Some(0),
            confirmed_at: drivesync_engine::Timestamp { unix_millis: 0 },
        };
        history.show(Some(std::slice::from_ref(&entry)), &[], 120_000);
        let row = history
            .list
            .first_child()
            .and_downcast::<adw::ActionRow>()
            .unwrap();
        assert_eq!(row.title(), "<draft>&.docx");
        assert_eq!(row.subtitle().unwrap(), "Uploaded • 2 minutes ago");
        history.show(Some(std::slice::from_ref(&entry)), &[], 180_000);
        assert_eq!(history.list.first_child().unwrap(), row);
        assert_eq!(row.subtitle().unwrap(), "Uploaded • 3 minutes ago");
        history.clear();
        assert!(!history.widget.is_visible());
        assert!(history.list.first_child().is_none());
        history.show(Some(&[]), &[], 120_000);
        assert!(history.widget.is_visible());
        assert!(history.state.is_visible());
        assert!(!history.list.is_visible());
    }
}
