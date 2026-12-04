use super::*;

pub(super) struct AccountHealthRow {
    pub(super) widget: gtk::ListBoxRow,
    provider_icon: gtk::Box,
    name: gtk::Label,
    provider: gtk::Label,
    health_icon: gtk::Image,
    pub(super) health: gtk::Label,
    pub(super) storage: gtk::Box,
    pub(super) progress: gtk::ProgressBar,
    usage: gtk::Label,
    data: Option<AccountHealthData>,
}

impl AccountHealthRow {
    pub(super) fn new(data: AccountHealthData) -> Self {
        let widget = gtk::ListBoxRow::new();
        widget.set_activatable(true);
        widget.set_widget_name("account-health-row");
        let layout = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .margin_top(12)
            .margin_bottom(12)
            .margin_start(12)
            .margin_end(12)
            .build();
        let provider_icon = gtk::Box::new(gtk::Orientation::Vertical, 0);
        provider_icon.set_valign(gtk::Align::Center);
        layout.append(&provider_icon);
        let details = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(4)
            .hexpand(true)
            .build();
        let name = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["heading"])
            .build();
        let provider = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["dim-label"])
            .build();
        details.append(&name);
        details.append(&provider);
        let status = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let health_icon = gtk::Image::new();
        let health = gtk::Label::builder().xalign(0.0).wrap(true).build();
        status.append(&health_icon);
        status.append(&health);
        details.append(&status);
        let storage = gtk::Box::new(gtk::Orientation::Vertical, 4);
        let progress = gtk::ProgressBar::new();
        let usage = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .css_classes(["dim-label", "caption"])
            .build();
        storage.append(&progress);
        storage.append(&usage);
        details.append(&storage);
        layout.append(&details);
        let arrow = gtk::Image::from_icon_name("go-next-symbolic");
        arrow.add_css_class("dim-label");
        layout.append(&arrow);
        widget.set_child(Some(&layout));
        let mut row = Self {
            widget,
            provider_icon,
            name,
            provider,
            health_icon,
            health,
            storage,
            progress,
            usage,
            data: None,
        };
        row.update(data);
        row
    }

    pub(super) fn update(&mut self, data: AccountHealthData) {
        if self.data.as_ref() == Some(&data) {
            return;
        }
        if self
            .data
            .as_ref()
            .is_none_or(|old| old.provider_icon_svg != data.provider_icon_svg)
        {
            if let Some(child) = self.provider_icon.first_child() {
                self.provider_icon.remove(&child);
            }
            let icon = data
                .provider_icon_svg
                .as_deref()
                .map(|svg| crate::ui::components::svg_icon(svg, 32))
                .unwrap_or_else(|| gtk::Image::from_icon_name("cloud-symbolic"));
            self.provider_icon.append(&icon);
        }
        self.name.set_label(&data.display_name);
        self.name.set_tooltip_text(Some(&data.display_name));
        self.provider.set_label(&data.provider_name);
        self.provider.set_tooltip_text(Some(&data.provider_name));
        let (title, _, icon, style, _) = data.health.presentation();
        self.health.set_label(&gettext(title));
        self.health_icon.set_icon_name(Some(icon));
        self.health_icon.remove_css_class("success");
        self.health_icon.remove_css_class("warning");
        if !style.is_empty() {
            self.health_icon.add_css_class(style);
        }
        self.storage.set_visible(data.storage.is_some());
        if let Some(storage) = &data.storage {
            let used = gtk::glib::format_size(storage.used_bytes);
            if let Some(total) = storage.total_bytes {
                let text = gettext("{used} of {total} used")
                    .replace("{used}", &used)
                    .replace("{total}", &gtk::glib::format_size(total));
                self.usage.set_label(&text);
                self.progress.set_visible(total > 0);
                if total > 0 {
                    self.progress
                        .set_fraction((storage.used_bytes as f64 / total as f64).clamp(0.0, 1.0));
                }
                self.progress
                    .update_property(&[gtk::accessible::Property::Label(&text)]);
            } else {
                self.usage
                    .set_label(&gettext("{used} used").replace("{used}", &used));
                self.progress.set_visible(false);
            }
        }
        self.data = Some(data);
    }
}
