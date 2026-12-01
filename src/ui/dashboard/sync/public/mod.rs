//! Reusable consumers of immutable public views. GTK ownership stays on the GLib context.
mod card;
mod card_animation;
mod detectors;
mod labels;
mod presentation;
use adw::{gtk, prelude::*};
use drivesync_engine::sync_view::*;
use gettextrs::gettext;
use std::{cell::RefCell, rc::Rc};

fn label(style: &str) -> gtk::Label {
    gtk::Label::builder()
        .css_classes([style])
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .justify(gtk::Justification::Center)
        .build()
}
fn subtitle(row: &adw::ActionRow, text: &str) {
    if row.subtitle().as_deref().unwrap_or("") != text {
        row.set_subtitle(text);
    }
}
#[derive(Clone)]
pub struct AccountStatus {
    pub widget: gtk::Box,
    title: gtk::Label,
    icon: gtk::Image,
    item: gtk::Label,
    measurement: gtk::Label,
    operation: Rc<RefCell<card::CardState<(drivesync_engine::AccountId, ActivityKey)>>>,
    progress: gtk::ProgressBar,
    progress_content: gtk::Box,
    indeterminate: Rc<card_animation::Animation>,
    account: Rc<RefCell<String>>,
    detectors: detectors::Detectors,
    pub details: gtk::Button,
    pub problem_indicator: gtk::Button,
}
impl AccountStatus {
    #[cfg(test)]
    pub fn summary_text(&self) -> String {
        self.title.text().into()
    }
    pub fn new() -> Self {
        let widget = gtk::Box::new(gtk::Orientation::Vertical, 12);
        let problem_indicator = gtk::Button::builder()
            .icon_name("dialog-warning-symbolic")
            .css_classes(["flat", "warning"])
            .build();
        problem_indicator.set_widget_name("dashboard-sync-problems");
        problem_indicator.set_tooltip_text(Some(&gettext("Attention required")));
        problem_indicator.update_property(&[gtk::accessible::Property::Label(&gettext(
            "Attention required",
        ))]);
        problem_indicator.set_visible(false);
        let card = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(12)
            .css_classes(["card"])
            .build();
        let body = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .margin_top(24)
            .margin_bottom(24)
            .margin_start(24)
            .margin_end(24)
            .build();
        // Single-line labels reserve their font-derived height even when empty.
        let region_label = |style: &str| {
            let label = label(style);
            label.set_wrap(false);
            label.set_single_line_mode(true);
            label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            label.set_width_chars(1);
            label.set_hexpand(true);
            label.settings().connect_gtk_font_name_notify({
                let label = label.downgrade();
                move |_| {
                    if let Some(label) = label.upgrade() {
                        // Refresh cached layouts even when an unchanged caption is unmapped.
                        label.set_attributes(Some(&gtk::pango::AttrList::new()));
                    }
                }
            });
            label
        };
        let title = region_label("title-2");
        title.set_label(&labels::summary(Summary::NotStarted));
        let icon = gtk::Image::from_icon_name("view-refresh-symbolic");
        icon.set_pixel_size(32);
        body.append(&icon);
        body.append(&title);
        let item = region_label("dim-label");
        item.set_label(&gettext("Waiting for initialization"));
        item.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        body.append(&item);
        let progress = gtk::ProgressBar::new();
        progress.update_property(&[gtk::accessible::Property::Label(&gettext(
            "Synchronization progress",
        ))]);

        let progress_region = gtk::Overlay::new();
        progress_region.set_child(Some(&progress));
        progress.set_valign(gtk::Align::Center);
        let progress_content = gtk::Box::new(gtk::Orientation::Vertical, 6);
        progress_content.append(&progress_region);
        let metrics = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let measurement = region_label("caption");
        measurement.set_label(&gettext("Waiting for initialization"));
        measurement.add_css_class("dim-label");
        measurement.set_xalign(0.5);
        let indeterminate = card_animation::Animation::attach(&progress, &measurement);
        metrics.append(&measurement);
        let metric_region = gtk::Overlay::new();
        metric_region.set_child(Some(&metrics));
        metrics.set_valign(gtk::Align::Center);
        progress_content.append(&metric_region);
        let progress_area = gtk::Overlay::new();
        progress_area.set_child(Some(&progress_content));
        body.append(&progress_area);
        card.append(&body);
        widget.append(&card);
        let detectors = detectors::Detectors::new();
        widget.append(&detectors.widget);
        let details = gtk::Button::with_label(&gettext("Synchronization problems"));
        details.set_valign(gtk::Align::Center);
        details.set_halign(gtk::Align::Center);
        details.set_visible(false);
        problem_indicator.connect_clicked({
            let details = details.downgrade();
            move |_| {
                if let Some(details) = details.upgrade() {
                    details.emit_clicked();
                }
            }
        });
        let icon_region = gtk::Overlay::new();
        body.remove(&icon);
        icon_region.set_child(Some(&icon));
        details.set_halign(gtk::Align::End);
        details.set_valign(gtk::Align::Center);
        details.set_label("");
        details.set_icon_name("dialog-warning-symbolic");
        details.add_css_class("flat");
        details.set_tooltip_text(Some(&gettext("Synchronization problems")));
        details.update_property(&[gtk::accessible::Property::Label(&gettext(
            "Synchronization problems",
        ))]);
        icon_region.add_overlay(&details);
        body.prepend(&icon_region);

        Self {
            widget,
            title,
            icon,
            item,
            measurement,
            operation: Rc::default(),
            progress,
            progress_content,
            indeterminate,
            account: Rc::default(),
            detectors,
            details,
            problem_indicator,
        }
    }
    #[cfg(test)]
    fn render_summary(&self, state: &State, activity: Option<&card::CardText>) {
        let fallback = card::CardText::from_state(state);
        self.render_card(state, activity.unwrap_or(&fallback));
    }
    fn render_card(&self, state: &State, text: &card::CardText) {
        self.progress_content.set_opacity(1.0);
        let needs_details = state.summary == Summary::NeedsAttention;
        self.problem_indicator
            .set_visible(state.attention.has_problem());
        self.details.set_visible(needs_details);
        let set = |label: &gtk::Label, text: &str| {
            let line = if text.is_empty() {
                "\u{a0}".into()
            } else {
                text.replace(['\n', '\r'], " ")
            };
            if label.text() != line {
                label.set_label(&line);
            }
            let tooltip = (!text.is_empty()).then_some(text);
            if label.tooltip_text().as_deref() != tooltip {
                label.set_tooltip_text(tooltip);
            }
        };
        set(&self.title, &text.title);
        if self.icon.icon_name().as_deref() != Some(text.icon) {
            self.icon.set_icon_name(Some(text.icon));
        }
        set(&self.item, &text.item);
        let caption = [&text.progress.text, &text.progress.secondary]
            .into_iter()
            .filter(|s| !s.is_empty())
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(" · ");
        set(&self.measurement, &caption);
        let abstract_progress = !text.progress.inactive && text.progress.fraction.is_none();
        let key = format!("{}:{}:{}", self.account.borrow(), text.icon, text.title);
        self.indeterminate
            .update(&self.progress, &self.measurement, &key, abstract_progress);
        if !abstract_progress {
            self.progress
                .set_fraction(text.progress.fraction.unwrap_or(0.0));
            self.progress
                .reset_property(gtk::AccessibleProperty::ValueText);
        }
    }
    pub fn update(&self, v: &AccountView) {
        *self.account.borrow_mut() = format!("{:?}", v.account);
        self.detectors.update(v);
        let mut operation = self.operation.borrow_mut();
        let activity = v
            .featured()
            .filter(|a| {
                matches!(v.state.lifecycle, Lifecycle::Starting | Lifecycle::Active)
                    && matches!(v.state.summary, Summary::Starting | Summary::Synchronizing)
                    && !detectors::is_detector(a.kind)
                    && !matches!(a.state, ActivityState::Finished(_))
                    && (a.state != ActivityState::Waiting(WaitReason::NextObservation)
                        || a.steps.iter().any(|s| s.state == ActivityState::Running))
            })
            .map(|a| ((v.account.clone(), a.id), card::CardText::from_action(a)));
        let fallback = card::CardText::from_view(v);
        self.render_card(&v.state, operation.update(activity).unwrap_or(&fallback));
    }
}

#[cfg(test)]
mod tests;
