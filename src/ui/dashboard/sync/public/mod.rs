//! Reusable consumers of immutable public views. GTK ownership stays on the GLib context.
mod card;
mod detectors;
mod labels;
mod presentation;
use adw::{gtk, prelude::*};
use drivesync_engine::sync_view::*;
use gettextrs::gettext;
use presentation::*;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

fn label(style: &str) -> gtk::Label {
    gtk::Label::builder()
        .css_classes([style])
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        .justify(gtk::Justification::Center)
        .build()
}
fn set(label: &gtk::Label, text: &str) {
    if label.text() != text {
        label.set_label(text);
    }
    label.set_visible(!text.is_empty());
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
    secondary_metric: gtk::Label,
    operation: Rc<RefCell<card::CardState<(drivesync_engine::AccountId, ActivityKey)>>>,
    progress: gtk::ProgressBar,
    progress_content: gtk::Box,
    indeterminate: Rc<Cell<bool>>,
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
            label
        };
        let title = region_label("title-2");
        let icon = gtk::Image::from_icon_name("view-refresh-symbolic");
        icon.set_pixel_size(32);
        body.append(&icon);
        body.append(&title);
        let item = region_label("dim-label");
        item.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        body.append(&item);
        let progress = gtk::ProgressBar::builder().opacity(0.0).build();
        progress.update_property(&[gtk::accessible::Property::Label(&gettext(
            "Synchronization progress",
        ))]);
        progress.update_state(&[gtk::accessible::State::Hidden(true)]);
        let indeterminate = Rc::new(Cell::new(false));
        let tick_indeterminate = indeterminate.clone();
        let last_pulse = Cell::new(0);
        progress.add_tick_callback(move |bar, clock| {
            if bar.is_visible()
                && tick_indeterminate.get()
                && clock.frame_time() - last_pulse.get() >= 100_000
            {
                bar.pulse();
                last_pulse.set(clock.frame_time());
            }
            gtk::glib::ControlFlow::Continue
        });
        let progress_region = gtk::Overlay::new();
        let progress_line = region_label("caption");
        progress_line.set_label("0123456789 MB/s · 100%");
        progress_line.set_opacity(0.0);
        progress_line.update_state(&[gtk::accessible::State::Hidden(true)]);
        progress_region.set_child(Some(&progress_line));
        progress_region.add_overlay(&progress);
        progress.set_valign(gtk::Align::Center);
        let progress_content = gtk::Box::new(gtk::Orientation::Vertical, 6);
        progress_content.append(&progress_region);
        let metrics = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let measurement = region_label("caption");
        measurement.add_css_class("dim-label");
        measurement.set_xalign(0.0);
        let secondary_metric = region_label("caption");
        secondary_metric.add_css_class("dim-label");
        secondary_metric.set_xalign(1.0);
        metrics.set_homogeneous(true);
        metrics.append(&measurement);
        metrics.append(&secondary_metric);
        // A numeric exemplar reserves the caption's full font extents even with no metrics.
        let metric_region = gtk::Overlay::new();
        let metric_line = region_label("caption");
        metric_line.set_label("0123456789 MB/s · 100%");
        metric_line.set_opacity(0.0);
        metric_line.update_state(&[gtk::accessible::State::Hidden(true)]);
        metric_region.set_child(Some(&metric_line));
        metric_region.add_overlay(&metrics);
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
        details.add_css_class("suggested-action");
        details.set_visible(false);
        problem_indicator.connect_clicked({
            let details = details.downgrade();
            move |_| {
                if let Some(details) = details.upgrade() {
                    details.emit_clicked();
                }
            }
        });
        // Reuse the reserved progress area without adding a new card row.
        progress_area.add_overlay(&details);

        Self {
            widget,
            title,
            icon,
            item,
            measurement,
            secondary_metric,
            operation: Rc::default(),
            progress,
            progress_content,
            indeterminate,
            detectors,
            details,
            problem_indicator,
        }
    }
    fn render_summary(&self, state: &State, activity: Option<&card::CardText>) {
        let needs_details = state.summary == Summary::NeedsAttention;
        self.problem_indicator
            .set_visible(state.attention.has_problem());
        self.details.set_visible(needs_details);
        self.progress_content
            .set_opacity(if needs_details { 0.0 } else { 1.0 });
        self.progress_content
            .update_state(&[gtk::accessible::State::Hidden(needs_details)]);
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
        let fallback = card::CardText::from_state(state);
        let text = activity.unwrap_or(&fallback);
        set(&self.title, &text.title);
        if self.icon.icon_name().as_deref() != Some(text.icon) {
            self.icon.set_icon_name(Some(text.icon));
        }
        set(&self.item, &text.item);
        set(&self.measurement, &text.progress.text);
        set(&self.secondary_metric, &text.progress.secondary);
        let visible = !text.progress.hidden;
        // Opacity preserves the themed trough's allocation in idle states.
        let opacity = if visible { 1.0 } else { 0.0 };
        if self.progress.opacity() != opacity {
            self.progress.set_opacity(opacity);
            self.progress
                .update_state(&[gtk::accessible::State::Hidden(!visible)]);
        }
        let fraction = text.progress.fraction;
        let pulse = visible && fraction.is_none();
        let was_pulsing = self.indeterminate.replace(pulse);
        if let Some(fraction) = fraction {
            if was_pulsing || self.progress.fraction() != fraction {
                self.progress.set_fraction(fraction);
            }
        } else if !pulse && self.progress.fraction() != 0.0 {
            self.progress.set_fraction(0.0);
        }
    }
    pub fn update(&self, v: &AccountView) {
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
        self.render_summary(&v.state, operation.update(activity));
    }
}

#[cfg(test)]
mod tests;
