//! Functional health presentation without Engine dependencies.
use adw::{gtk, prelude::*};
use gettextrs::gettext;
use std::{cell::Cell, rc::Rc};

/// Functional health, independent of the current operational activity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncHealth {
    Healthy,
    Pending,
    NeedsAttention,
    #[allow(
        dead_code,
        reason = "The public Engine view has no historical first-sync evidence"
    )]
    InitialSync,
}

impl SyncHealth {
    pub(super) fn presentation(
        self,
    ) -> (&'static str, &'static str, &'static str, &'static str, bool) {
        match self {
            Self::Healthy => (
                "Everything is in order",
                "Synchronization is working normally.",
                "object-select-symbolic",
                "success",
                false,
            ),
            Self::Pending => (
                "Synchronization issues",
                "There are issues that need to be resolved.",
                "dialog-warning-symbolic",
                "warning",
                true,
            ),
            Self::NeedsAttention => (
                "Attention required",
                "Synchronization could not be confirmed.",
                "dialog-warning-symbolic",
                "warning",
                true,
            ),
            Self::InitialSync => (
                "First synchronization",
                "Preparing and synchronizing your files for the first time.",
                "view-refresh-symbolic",
                "",
                false,
            ),
        }
    }
}

/// A native row whose owner supplies both health and the action for actionable states.
#[derive(Clone)]
pub struct SyncHealthCard {
    pub widget: adw::PreferencesGroup,
    row: adw::ActionRow,
    icon: gtk::Image,
    arrow: gtk::Image,
    health: Rc<Cell<Option<SyncHealth>>>,
}

impl SyncHealthCard {
    pub fn new() -> Self {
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

    pub fn update(&self, health: SyncHealth) {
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

    pub fn connect_activated(&self, callback: impl Fn(SyncHealth) + 'static) {
        let health = self.health.clone();
        self.row.connect_activated(move |_| {
            if let Some(value @ (SyncHealth::Pending | SyncHealth::NeedsAttention)) = health.get() {
                callback(value);
            }
        });
    }

    /// Create an updater that does not keep the widget alive.
    pub fn weak_updater(&self) -> impl Fn(SyncHealth) -> bool + 'static {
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
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires an isolated GTK display"]
    fn sync_health_card_visual_fixture() {
        adw::init().unwrap();
        let card = SyncHealthCard::new();
        let calls = Rc::new(Cell::new(0));
        card.connect_activated({
            let calls = calls.clone();
            move |_| calls.set(calls.get() + 1)
        });
        let window = gtk::Window::builder()
            .default_width(420)
            .child(&card.widget)
            .build();
        window.present();
        for theme in [adw::ColorScheme::ForceLight, adw::ColorScheme::ForceDark] {
            adw::StyleManager::default().set_color_scheme(theme);
            let mut heights = Vec::new();
            for (state, actionable) in [
                (SyncHealth::Healthy, false),
                (SyncHealth::Pending, true),
                (SyncHealth::NeedsAttention, true),
                (SyncHealth::InitialSync, false),
                (SyncHealth::Healthy, false),
            ] {
                card.update(state);
                assert_eq!(card.row.is_activatable(), actionable);
                assert_eq!(card.arrow.is_visible(), actionable);
                heights.push(card.row.measure(gtk::Orientation::Vertical, 320).0);
                assert!(
                    gtk::IconTheme::for_display(&gtk::gdk::Display::default().unwrap())
                        .has_icon(card.icon.icon_name().unwrap().as_str())
                );
                let before = calls.get();
                card.row.emit_by_name::<()>("activated", &[]);
                assert_eq!(calls.get(), before + usize::from(actionable));
            }
            assert!(heights.iter().all(|height| *height == heights[0]));
        }
        window.close();
    }
}
