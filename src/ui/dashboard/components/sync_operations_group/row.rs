//! One operation's widgets and mapped-only native progress animation.
use crate::ui::dashboard::presentation::operations::OperationData;
use adw::{gtk, prelude::*};
use gettextrs::gettext;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

#[derive(Default)]
struct Pulse {
    active: Cell<bool>,
    last: Cell<i64>,
    tick: RefCell<Option<gtk::TickCallbackId>>,
    settings_handler: RefCell<Option<(gtk::Settings, gtk::glib::SignalHandlerId)>>,
}

impl Pulse {
    fn attach(bar: &gtk::ProgressBar) -> Rc<Self> {
        let pulse = Rc::new(Self::default());
        bar.connect_map({
            let pulse = pulse.clone();
            move |bar| pulse.start(bar)
        });
        bar.connect_unmap({
            let pulse = pulse.clone();
            move |_| pulse.stop()
        });
        let settings = bar.settings();
        let handler = settings.connect_gtk_enable_animations_notify({
            let pulse = Rc::downgrade(&pulse);
            let bar = bar.downgrade();
            move |_| {
                if let (Some(pulse), Some(bar)) = (pulse.upgrade(), bar.upgrade()) {
                    pulse.stop();
                    pulse.start(&bar);
                }
            }
        });
        *pulse.settings_handler.borrow_mut() = Some((settings, handler));
        pulse
    }
    fn update(self: &Rc<Self>, bar: &gtk::ProgressBar, active: bool) {
        self.active.set(active);
        if active {
            bar.update_property(&[gtk::accessible::Property::ValueText(&gettext(
                "Activity in progress",
            ))]);
            self.start(bar);
        } else {
            self.stop();
            bar.reset_property(gtk::AccessibleProperty::ValueText);
        }
    }
    fn start(self: &Rc<Self>, bar: &gtk::ProgressBar) {
        if !self.active.get()
            || !bar.is_mapped()
            || self.tick.borrow().is_some()
            || !bar.settings().is_gtk_enable_animations()
        {
            return;
        }
        let weak = Rc::downgrade(self);
        *self.tick.borrow_mut() = Some(bar.add_tick_callback(move |bar, clock| {
            let Some(pulse) = weak.upgrade() else {
                return gtk::glib::ControlFlow::Break;
            };
            let now = clock.frame_time();
            if now - pulse.last.get() >= 100_000 {
                pulse.last.set(now);
                bar.pulse();
            }
            gtk::glib::ControlFlow::Continue
        }));
    }
    fn stop(&self) {
        if let Some(tick) = self.tick.borrow_mut().take() {
            tick.remove();
        }
        self.last.set(0);
    }
}
impl Drop for Pulse {
    fn drop(&mut self) {
        if let Some((settings, handler)) = self.settings_handler.get_mut().take() {
            settings.disconnect(handler);
        }
    }
}

pub(in crate::ui::dashboard) struct SyncOperationRow {
    pub(in crate::ui::dashboard) widget: gtk::ListBoxRow,
    icon: gtk::Image,
    item: gtk::Label,
    description: gtk::Label,
    progress: gtk::ProgressBar,
    detail: gtk::Label,
    speed: gtk::Label,
    pulse: Rc<Pulse>,
    retained_item: RefCell<String>,
    retained_measurement: RefCell<String>,
}
impl SyncOperationRow {
    #[cfg(test)]
    pub(in crate::ui::dashboard) fn item_text(&self) -> String {
        self.item.text().into()
    }
    pub(in crate::ui::dashboard) fn new() -> Self {
        let widget = gtk::ListBoxRow::new();
        widget.set_activatable(false);
        let layout = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .margin_top(12)
            .margin_bottom(12)
            .margin_start(12)
            .margin_end(12)
            .build();
        let icon = gtk::Image::new();
        icon.set_valign(gtk::Align::Start);
        icon.set_pixel_size(24);
        layout.append(&icon);
        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(4)
            .hexpand(true)
            .build();
        let make_label = |style: &str| {
            gtk::Label::builder()
                .xalign(0.0)
                .width_chars(1)
                .hexpand(true)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .css_classes([style])
                .build()
        };
        let item = make_label("heading");
        let description = make_label("dim-label");
        let progress = gtk::ProgressBar::new();
        progress.set_margin_top(4);
        progress.update_property(&[gtk::accessible::Property::Label(&gettext(
            "Synchronization progress",
        ))]);
        let metrics = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let detail = make_label("caption");
        detail.add_css_class("dim-label");
        let speed = gtk::Label::builder()
            .xalign(1.0)
            .css_classes(["caption", "dim-label"])
            .build();
        metrics.append(&detail);
        metrics.append(&speed);
        content.append(&item);
        content.append(&description);
        content.append(&progress);
        content.append(&metrics);
        layout.append(&content);
        widget.set_child(Some(&layout));
        let pulse = Pulse::attach(&progress);
        Self {
            widget,
            icon,
            item,
            description,
            progress,
            detail,
            speed,
            pulse,
            retained_item: RefCell::default(),
            retained_measurement: RefCell::default(),
        }
    }
    pub(in crate::ui::dashboard) fn update(&self, data: &OperationData) {
        self.icon.set_icon_name(Some(data.icon));
        let mut item = self.retained_item.borrow_mut();
        if !data.item.is_empty() {
            item.clone_from(&data.item);
        }
        let has_item = !item.is_empty();
        let displayed_item = if has_item { &*item } else { &data.description };
        self.item
            .set_label(&displayed_item.replace(['\n', '\r'], " "));
        self.item.set_tooltip_text(Some(displayed_item));
        let secondary = if has_item { &data.description } else { "" };
        self.description
            .set_label(&secondary.replace(['\n', '\r'], " "));
        self.description
            .set_tooltip_text(has_item.then_some(data.description.as_str()));
        let progress_title = if data.transfer_active {
            gettext("Transfer progress")
        } else {
            gettext("Synchronization progress")
        };
        let progress_label = if has_item {
            format!("{progress_title} · {} · {displayed_item}", data.description)
        } else {
            format!("{progress_title} · {displayed_item}")
        };
        self.progress
            .update_property(&[gtk::accessible::Property::Label(&progress_label)]);
        let mut retained = self.retained_measurement.borrow_mut();
        if data.transfer_active {
            retained.clear();
        }
        if !data.measurement.is_empty() {
            retained.clone_from(&data.measurement);
        }
        let measurement = if data.transfer_active || !data.measurement.is_empty() {
            &data.measurement
        } else {
            &retained
        };
        let text = if measurement.is_empty() {
            data.detail.clone()
        } else if data.fraction.is_some() {
            format!("{measurement} · {}", data.percent)
        } else {
            format!("{} · {}", data.detail, measurement)
        };
        self.detail.set_label(&text);
        self.detail.set_tooltip_text(Some(&text));
        self.speed.set_label(&data.speed);
        self.pulse.update(&self.progress, data.fraction.is_none());
        if let Some(fraction) = data.fraction {
            self.progress.set_fraction(fraction);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> OperationData {
        OperationData {
            item: "a very long file name.mp4".into(),
            description: "Downloading file · Account".into(),
            icon: "folder-download-symbolic",
            fraction: Some(0.48),
            measurement: "240 MB of 500 MB".into(),
            percent: "48%".into(),
            transfer_active: true,
            speed: "12 MB/s".into(),
            detail: "Transferring file".into(),
        }
    }

    #[test]
    #[ignore = "requires an isolated GTK display"]
    fn row_preserves_identity_and_only_animates_when_mapped() {
        adw::init().unwrap();
        let row = SyncOperationRow::new();
        let list = gtk::ListBox::new();
        list.append(&row.widget);
        let window = gtk::Window::builder()
            .child(&list)
            .default_width(420)
            .build();
        let mut data = sample();
        row.update(&data);
        assert_eq!(row.progress.fraction(), 0.48);
        assert_eq!(row.detail.text(), "240 MB of 500 MB · 48%");
        assert!(!row.pulse.active.get());
        assert_eq!(row.speed.text(), "12 MB/s");
        data.item.clear();
        data.fraction = None;
        data.measurement.clear();
        data.transfer_active = false;
        data.speed.clear();
        data.detail = "Verifying integrity".into();
        row.update(&data);
        assert_eq!(row.item.text(), "a very long file name.mp4");
        assert_eq!(row.detail.text(), "Verifying integrity · 240 MB of 500 MB");
        assert_eq!(row.speed.text(), "");
        assert!(row.pulse.active.get());
        assert!(row.pulse.tick.borrow().is_none());
        window.present();
        while gtk::glib::MainContext::default().iteration(false) {}
        if row.progress.settings().is_gtk_enable_animations() {
            assert!(row.pulse.tick.borrow().is_some());
        }
        let settings = row.progress.settings();
        let enabled = settings.is_gtk_enable_animations();
        settings.set_gtk_enable_animations(false);
        assert!(row.pulse.tick.borrow().is_none());
        settings.set_gtk_enable_animations(true);
        assert!(row.pulse.tick.borrow().is_some());
        data.item = "renamed during synchronization.mp4".into();
        row.update(&data);
        assert_eq!(row.item_text(), data.item);
        assert_eq!(row.item.tooltip_text().as_deref(), Some(data.item.as_str()));
        data.item.clear();
        row.update(&data);
        assert_eq!(row.item_text(), "renamed during synchronization.mp4");
        window.set_visible(false);
        assert!(row.pulse.tick.borrow().is_none());
        window.close();
        settings.set_gtk_enable_animations(enabled);
    }
}
