//! Functional health presentation without Engine dependencies.
use adw::{gtk, prelude::*};
use gettextrs::gettext;
use std::{cell::Cell, rc::Rc};

use crate::ui::dashboard::presentation::health::models::SyncHealth;

/// A native row whose owner supplies both health and the action for actionable states.
#[derive(Clone)]
pub(in crate::ui::dashboard) struct SyncStatusCard {
    pub(in crate::ui::dashboard) widget: adw::PreferencesGroup,
    row: adw::ActionRow,
    icon: gtk::Image,
    arrow: gtk::Image,
    health: Rc<Cell<Option<SyncHealth>>>,
}

impl SyncStatusCard {
    pub(in crate::ui::dashboard) fn new() -> Self {
        let widget = adw::PreferencesGroup::new();
        let row = adw::ActionRow::builder().use_markup(false).build();
        row.set_title_lines(1);
        row.set_subtitle_lines(1);
        row.set_widget_name("sync-health-card");
        let icon = gtk::Image::new();
        icon.set_pixel_size(24);
        let arrow = gtk::Image::from_icon_name("go-next-symbolic");
        arrow.add_css_class("dim-label");
        row.add_prefix(&icon);
        row.add_suffix(&arrow);
        widget.add(&row);
        Self {
            widget,
            row,
            icon,
            arrow,
            health: Rc::new(Cell::new(None)),
        }
    }

    pub(in crate::ui::dashboard) fn update(&self, health: SyncHealth) {
        if self.health.replace(Some(health)) == Some(health) {
            return;
        }
        let (title, subtitle, icon, style, actionable) = health.presentation();
        self.row.set_title(&gettext(title));
        self.row.set_subtitle(&gettext(subtitle));
        self.row.set_tooltip_text(Some(&gettext(subtitle)));
        self.icon.set_icon_name(Some(icon));
        self.icon.remove_css_class("success");
        self.icon.remove_css_class("warning");
        if !style.is_empty() {
            self.icon.add_css_class(style);
        }
        self.arrow.set_visible(actionable);
        self.row.set_activatable(actionable);
    }

    /// Notify the owner only for pending or attention-required health states.
    pub(in crate::ui::dashboard) fn connect_activated(
        &self,
        callback: impl Fn(SyncHealth) + 'static,
    ) {
        let health = self.health.clone();
        self.row.connect_activated(move |_| {
            if let Some(value @ (SyncHealth::Pending | SyncHealth::NeedsAttention)) = health.get() {
                callback(value);
            }
        });
    }

    /// Create an updater that does not keep the widget alive.
    pub(in crate::ui::dashboard) fn weak_updater(&self) -> impl Fn(SyncHealth) -> bool + 'static {
        let widget = self.widget.downgrade();
        let row = self.row.downgrade();
        let icon = self.icon.downgrade();
        let arrow = self.arrow.downgrade();
        let health = self.health.clone();
        move |value| {
            let (Some(widget), Some(row), Some(icon), Some(arrow)) = (
                widget.upgrade(),
                row.upgrade(),
                icon.upgrade(),
                arrow.upgrade(),
            ) else {
                return false;
            };
            Self {
                widget,
                row,
                icon,
                arrow,
                health: health.clone(),
            }
            .update(value);
            true
        }
    }
}

#[cfg(test)]
mod tests;
