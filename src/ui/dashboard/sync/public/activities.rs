//! Reusable presentation of the three independent synchronization activities.
use super::{activities_data::*, presentation::number, subtitle};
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
pub(crate) struct SyncActivitiesGroup {
    pub widget: adw::PreferencesGroup,
    rows: [ActivityRow; 3],
}
impl SyncActivitiesGroup {
    pub fn new() -> Self {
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
    pub fn update(&self, data: &SyncActivitiesData) {
        for (row, data) in self.rows.iter().zip(data) {
            row.render(*data);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "Requires isolated GTK display"]
    fn activities_rows_remain_allocated_across_states() {
        adw::init().unwrap();
        crate::core::i18n::init();
        if let Ok(dir) = std::env::var("DRIVESYNC_PREVIEW_LOCALEDIR") {
            gettextrs::bindtextdomain("drivesync", dir).unwrap();
        }
        let group = SyncActivitiesGroup::new();
        for row in &group.rows {
            assert_eq!(
                row.image.icon_name().as_deref(),
                Some("emoji-recent-symbolic")
            );
        }
        let window = gtk::Window::builder()
            .child(&group.widget)
            .default_width(620)
            .build();
        window.present();
        let settle = || {
            let end = std::time::Instant::now() + std::time::Duration::from_millis(150);
            while std::time::Instant::now() < end {
                while gtk::glib::MainContext::default().iteration(false) {}
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        };
        settle();
        let rows: Vec<_> = group.rows.iter().map(|row| row.row.clone()).collect();
        let theme = gtk::IconTheme::for_display(&gtk::gdk::Display::default().unwrap());
        for icon in [
            "computer-symbolic",
            "weather-overcast-symbolic",
            "edit-find-symbolic",
            "emoji-recent-symbolic",
            "object-select-symbolic",
            "dialog-warning-symbolic",
        ] {
            assert!(theme.has_icon(icon), "{icon}");
        }
        let mut heights = None;
        for state in [
            ActivityStatus::Unknown,
            ActivityStatus::Running,
            ActivityStatus::Idle,
            ActivityStatus::Interrupted,
        ] {
            let data = [
                ActivityData {
                    count: Some(Count {
                        unit: Unit::EntriesVisited,
                        value: 238,
                    }),
                    status: state,
                    partial: false,
                },
                ActivityData {
                    count: Some(Count {
                        unit: Unit::ItemsCollected,
                        value: 836,
                    }),
                    status: state,
                    partial: false,
                },
                ActivityData {
                    count: Some(Count {
                        unit: Unit::Analyses,
                        value: 5236,
                    }),
                    status: state,
                    partial: false,
                },
            ];
            group.update(&data);
            settle();
            let actual: Vec<_> = group
                .rows
                .iter()
                .map(|r| (r.row.height(), r.indicator.width(), r.indicator.height()))
                .collect();
            assert!(actual
                .iter()
                .all(|(height, width, indicator_height)| *height > 0
                    && *width > 0
                    && *indicator_height > 0));
            if let Some(expected) = &heights {
                assert_eq!(expected, &actual);
            } else {
                heights = Some(actual);
            }
            for (expected, row) in rows.iter().zip(&group.rows) {
                assert_eq!(expected, &row.row);
                assert!(row.row.is_mapped());
                assert_eq!(row.spinner.is_spinning(), state == ActivityStatus::Running);
            }
        }
        group.update(&[
            ActivityData {
                count: Some(Count {
                    unit: Unit::EntriesVisited,
                    value: 238,
                }),
                status: ActivityStatus::Running,
                partial: false,
            },
            ActivityData {
                count: Some(Count {
                    unit: Unit::ItemsCollected,
                    value: 836,
                }),
                status: ActivityStatus::Idle,
                partial: false,
            },
            ActivityData {
                count: Some(Count {
                    unit: Unit::Analyses,
                    value: 5236,
                }),
                status: ActivityStatus::Unknown,
                partial: false,
            },
        ]);
        settle();
        assert!(group.rows[0].spinner.is_spinning());
        assert!(!group.rows[1].spinner.is_spinning());
        assert!(!group.rows[2].spinner.is_spinning());
        assert_eq!(
            group.rows[1].image.icon_name().as_deref(),
            Some("object-select-symbolic")
        );
        assert!(group.rows[0].row.subtitle().unwrap().contains("238"));
        assert!(group.rows[1].row.subtitle().unwrap().contains("836"));
        for scheme in [adw::ColorScheme::ForceLight, adw::ColorScheme::ForceDark] {
            adw::StyleManager::default().set_color_scheme(scheme);
            settle();
            assert!(group.rows.iter().all(|row| row.row.is_mapped()));
            if let Ok(dir) = std::env::var("DRIVESYNC_GUI_CAPTURES") {
                let snapshot = gtk::Snapshot::new();
                gtk::WidgetPaintable::new(Some(&window)).snapshot(
                    &snapshot,
                    window.width() as f64,
                    window.height() as f64,
                );
                window
                    .renderer()
                    .unwrap()
                    .render_texture(snapshot.to_node().unwrap(), None)
                    .save_to_png(format!("{dir}/sync-activities-{scheme:?}.png"))
                    .unwrap();
            }
        }
        window.close();
    }
}
