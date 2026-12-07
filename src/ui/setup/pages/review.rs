//! Final read-only review reports verified facts, with saved folder choices.
use super::super::components::Summary;
use adw::{gtk, prelude::*};
use gettextrs::gettext;
pub(in crate::ui::setup) struct ReviewPage {
    root: gtk::Box,
    summary: Summary,
    finish: gtk::Button,
    preferences: gtk::Label,
}
impl ReviewPage {
    pub(crate) fn new() -> Self {
        let root = super::content();
        root.set_widget_name("setup-review-page");
        let bytes = gtk::glib::Bytes::from_static(include_bytes!(
            "../../../../data/illustrations/drivesync-illustration.svg"
        ));
        // Match the wide artwork to the 120px header slot without enlarging it.
        let icon = gtk::gio::BytesIcon::new(&bytes);
        let paintable = gtk::IconTheme::for_display(&gtk::gdk::Display::default().unwrap())
            .lookup_by_gicon(
                &icon,
                224,
                1,
                gtk::TextDirection::None,
                gtk::IconLookupFlags::empty(),
            );
        let illustration = gtk::Picture::for_paintable(&paintable);
        illustration.set_size_request(224, 120);
        illustration.set_can_shrink(true);
        illustration.set_content_fit(gtk::ContentFit::Contain);
        illustration.set_halign(gtk::Align::Center);
        let header = super::PageHeader::new(
            "review",
            &illustration,
            &gettext("Review configuration"),
            &gettext("Review your connected account and selected folder."),
        );
        root.append(header.widget());
        let summary = Summary::new();
        root.append(summary.widget());
        let preferences = gtk::Label::builder()
            .wrap(true)
            .selectable(true)
            .justify(gtk::Justification::Center)
            .css_classes(["dim-label"])
            .build();
        preferences.set_widget_name("setup-review-preferences");
        root.append(&preferences);
        let start = gtk::Button::builder()
            .label(gettext("Finish setup"))
            .sensitive(false)
            .css_classes(["suggested-action"])
            .build();
        start.set_widget_name("setup-start");
        root.append(&start);
        Self {
            root,
            summary,
            finish: start,
            preferences,
        }
    }
    pub(crate) fn on_finish(&self, callback: impl Fn() + 'static) {
        self.finish.connect_clicked(move |_| callback());
    }
    pub(crate) fn widget(&self) -> &impl IsA<gtk::Widget> {
        &self.root
    }
    pub(crate) fn update(
        &self,
        provider: &str,
        account: &str,
        local: &str,
        remote: &str,
        enabled: bool,
        choices: (bool, drivesync_engine::SynchronizationPreferences),
    ) {
        let (on_demand, policy) = choices;
        self.summary.set_details(provider, account, local, remote);
        self.finish.set_sensitive(enabled);
        let direction = gettext(match policy.direction {
            drivesync_engine::SynchronizationDirection::Bidirectional => "Bidirectional",
            drivesync_engine::SynchronizationDirection::DownloadOnly => "Download only",
            drivesync_engine::SynchronizationDirection::UploadOnly => "Upload only",
        });
        let enabled = |value| gettext(if value { "On" } else { "Off" });
        self.preferences.set_label(&format!(
            "{} · {}: {}\n{}: {} · {}: {}",
            direction,
            gettext("On-demand files"),
            enabled(on_demand),
            gettext("Propagate deletions"),
            enabled(policy.propagate_deletions),
            gettext("Confirm deletions"),
            enabled(policy.confirm_deletions)
        ));
    }
}
