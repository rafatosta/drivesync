//! All per-account synchronization choices before completion.
use crate::ui::components::synchronization_options::SynchronizationOptions;
use adw::{gtk, prelude::*};
use drivesync_engine::SynchronizationPreferences;
use gettextrs::gettext;
pub(in crate::ui::setup) struct PreferencesPage {
    root: gtk::Box,
    options: SynchronizationOptions,
}
impl PreferencesPage {
    pub(crate) fn new() -> Self {
        let root = super::content();
        root.set_widget_name("setup-preferences-page");
        let icon = gtk::Image::from_icon_name("preferences-system-symbolic");
        icon.set_pixel_size(96);
        root.append(super::PageHeader::new("preferences", &icon, &gettext("Account preferences"), &gettext("Choose how this account synchronizes. You can change these options later in Preferences.")).widget());
        let group = adw::PreferencesGroup::new();
        let options = SynchronizationOptions::new(&group);
        root.append(&group);
        Self { root, options }
    }
    pub(crate) fn widget(&self) -> &impl IsA<gtk::Widget> {
        &self.root
    }
    pub(crate) fn update(
        &self,
        on_demand: bool,
        policy: SynchronizationPreferences,
        enabled: bool,
    ) {
        self.options.set(on_demand, policy);
        self.root.set_sensitive(enabled);
    }
    pub(crate) fn on_changed(&self, callback: impl Fn(bool, SynchronizationPreferences) + 'static) {
        self.options.on_changed(callback);
    }
}
