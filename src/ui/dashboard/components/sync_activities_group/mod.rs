//! Reusable presentation of the three independent synchronization activities.
use crate::ui::dashboard::presentation::{activities::*, operations::format::number};
use adw::{gtk, prelude::*};
use drivesync_engine::sync_view::Unit;
use gettextrs::{gettext, ngettext};
use std::{cell::Cell, rc::Rc};

fn detail(data: ActivityData) -> String {
    let Some(count) = data.count else {
        return gettext("Information unavailable");
    };
    let n = u32::try_from(count.value).unwrap_or(u32::MAX);
    let text = match count.unit {
        Unit::EntriesVisited => ngettext("{count} item visited", "{count} items visited", n),
        Unit::EntriesCompleted => ngettext("{count} item processed", "{count} items processed", n),
        Unit::ItemsChecked => ngettext("{count} item checked", "{count} items checked", n),
        Unit::ItemsCollected => ngettext("{count} item found", "{count} items found", n),
        Unit::Analyses => ngettext(
            "{count} analysis performed",
            "{count} analyses performed",
            n,
        ),
        _ => return gettext("Information unavailable"),
    }
    .replace("{count}", &number(count.value));
    if data.partial {
        gettext("Partial: {count}").replace("{count}", &text)
    } else {
        text
    }
}

#[derive(Clone)]
struct ActivityRow {
    row: adw::ActionRow,
    indicator: gtk::Stack,
    image: gtk::Image,
    spinner: gtk::Spinner,
    last: Rc<Cell<Option<ActivityData>>>,
}
impl ActivityRow {
    fn new(title: &str, icon: &str) -> Self {
        let row = adw::ActionRow::builder()
            .title(title)
            .use_markup(false)
            .title_lines(1)
            .subtitle_lines(1)
            .build();
        row.add_prefix(&gtk::Image::from_icon_name(icon));
        let indicator = gtk::Stack::new();
        indicator.set_valign(gtk::Align::Center);
        indicator.set_size_request(16, 16);
        let image = gtk::Image::new();
        image.set_pixel_size(16);
        let spinner = gtk::Spinner::new();
        spinner.add_css_class("accent");
        indicator.add_named(&image, Some("image"));
        indicator.add_named(&spinner, Some("spinner"));
        row.add_suffix(&indicator);
        Self {
            row,
            indicator,
            image,
            spinner,
            last: Rc::default(),
        }
    }
    fn render(&self, data: ActivityData) {
        let previous = self.last.replace(Some(data));
        if previous == Some(data) {
            return;
        }
        if previous.is_none_or(|old| old.count != data.count || old.partial != data.partial) {
            let text = detail(data);
            subtitle(&self.row, &text);
            self.row.set_tooltip_text(Some(&text));
        }
        if previous.is_some_and(|old| old.status == data.status) {
            return;
        }
        let (icon, label, style) = match data.status {
            ActivityStatus::Unknown => (
                "emoji-recent-symbolic",
                gettext("Waiting for activity information"),
                "dim-label",
            ),
            ActivityStatus::Idle => (
                "object-select-symbolic",
                gettext("Activity completed"),
                "success",
            ),
            ActivityStatus::Running => ("", gettext("Activity in progress"), "accent"),
            ActivityStatus::Interrupted => (
                "dialog-warning-symbolic",
                gettext("Activity interrupted or blocked"),
                "warning",
            ),
        };
        let running = data.status == ActivityStatus::Running;
        self.spinner.set_spinning(running);
        if !running {
            self.image.set_icon_name(Some(icon));
        }
        for class in ["dim-label", "success", "warning"] {
            self.image.remove_css_class(class);
        }
        if !running {
            self.image.add_css_class(style);
        }
        self.indicator
            .set_visible_child_name(if running { "spinner" } else { "image" });
        self.indicator.set_tooltip_text(Some(&label));
        self.indicator
            .update_property(&[gtk::accessible::Property::Label(&label)]);
        self.image
            .update_property(&[gtk::accessible::Property::Label(&label)]);
        self.spinner
            .update_property(&[gtk::accessible::Property::Label(&label)]);
    }
}

#[derive(Clone)]
pub(in crate::ui::dashboard) struct SyncActivitiesGroup {
    pub(in crate::ui::dashboard) widget: adw::PreferencesGroup,
    rows: [ActivityRow; 3],
}
impl SyncActivitiesGroup {
    pub(in crate::ui::dashboard) fn new() -> Self {
        let widget = adw::PreferencesGroup::builder()
            .title(gettext("Synchronization activities"))
            .build();
        let rows = [
            ActivityRow::new(&gettext("Local files"), "computer-symbolic"),
            ActivityRow::new(&gettext("Remote files"), "weather-overcast-symbolic"),
            ActivityRow::new(&gettext("Change analysis"), "edit-find-symbolic"),
        ];
        for row in &rows {
            widget.add(&row.row);
            row.render(ActivityData::default());
        }
        Self { widget, rows }
    }
    /// Render local observation, remote observation and analysis in that order.
    /// Activity completion is not evidence of functional convergence.
    pub(in crate::ui::dashboard) fn update(&self, data: &SyncActivitiesData) {
        for (row, data) in self.rows.iter().zip(data) {
            row.render(*data);
        }
    }
}

#[cfg(test)]
mod tests;

fn subtitle(row: &adw::ActionRow, text: &str) {
    if row.subtitle().as_deref().unwrap_or("") != text {
        row.set_subtitle(text);
    }
}
