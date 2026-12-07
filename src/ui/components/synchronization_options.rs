//! Shared account policy controls for setup and saved preferences.
use adw::{gtk, prelude::*};
use drivesync_engine::{
    SynchronizationDirection as Direction, SynchronizationPreferences as Policy,
};
use gettextrs::gettext;
use std::{cell::Cell, rc::Rc};
#[derive(Clone)]
pub(crate) struct SynchronizationOptions {
    direction: adw::ComboRow,
    on_demand: adw::SwitchRow,
    propagate: adw::SwitchRow,
    confirm: adw::SwitchRow,
    updating: Rc<Cell<bool>>,
}
impl SynchronizationOptions {
    pub(crate) fn new(group: &adw::PreferencesGroup) -> Self {
        let labels = [
            gettext("Bidirectional"),
            gettext("Download only"),
            gettext("Upload only"),
        ];
        let model = gtk::StringList::new(&labels.iter().map(String::as_str).collect::<Vec<_>>());
        let direction = adw::ComboRow::builder()
            .title(gettext("Synchronization direction"))
            .model(&model)
            .build();
        direction.set_widget_name("account-sync-direction");
        group.add(&direction);
        let on_demand = adw::SwitchRow::builder()
            .title(gettext("On-demand files"))
            .subtitle(gettext("Download remote files only when they are opened."))
            .build();
        on_demand.set_widget_name("preferences-on-demand");
        group.add(&on_demand);
        let propagate = adw::SwitchRow::builder()
            .title(gettext("Propagate deletions"))
            .subtitle(gettext(
                "Apply deletions to the other side, following the selected direction.",
            ))
            .active(true)
            .build();
        propagate.set_widget_name("account-propagate-deletions");
        group.add(&propagate);
        let confirm = adw::SwitchRow::builder()
            .title(gettext("Confirm deletions"))
            .subtitle(gettext(
                "Ask Yes or No before moving files to the trash on the other side.",
            ))
            .active(true)
            .build();
        confirm.set_widget_name("account-confirm-deletions");
        group.add(&confirm);
        let trash = adw::ActionRow::builder().title(gettext("Always use the trash")).subtitle(gettext("Files are never permanently deleted. If recoverable trash is unavailable, the operation is blocked.")).build();
        trash.add_suffix(&gtk::Image::from_icon_name("security-high-symbolic"));
        group.add(&trash);
        Self {
            direction,
            on_demand,
            propagate,
            confirm,
            updating: Rc::new(Cell::new(false)),
        }
    }
    pub(crate) fn set(&self, on_demand: bool, policy: Policy) {
        self.updating.set(true);
        self.direction.set_selected(match policy.direction {
            Direction::Bidirectional => 0,
            Direction::DownloadOnly => 1,
            Direction::UploadOnly => 2,
        });
        self.on_demand.set_active(on_demand);
        self.on_demand
            .set_sensitive(policy.direction != Direction::UploadOnly);
        self.propagate.set_active(policy.propagate_deletions);
        self.confirm.set_active(policy.confirm_deletions);
        self.confirm.set_sensitive(policy.propagate_deletions);
        self.updating.set(false);
    }
    fn values(&self) -> (bool, Policy) {
        (
            self.on_demand.is_active(),
            Policy {
                direction: match self.direction.selected() {
                    1 => Direction::DownloadOnly,
                    2 => Direction::UploadOnly,
                    _ => Direction::Bidirectional,
                },
                propagate_deletions: self.propagate.is_active(),
                confirm_deletions: self.confirm.is_active(),
            },
        )
    }
    pub(crate) fn updater(&self) -> Rc<dyn Fn(bool, Policy)> {
        let direction = self.direction.downgrade();
        let on_demand = self.on_demand.downgrade();
        let propagate = self.propagate.downgrade();
        let confirm = self.confirm.downgrade();
        let updating = self.updating.clone();
        Rc::new(move |enabled, policy| {
            let (Some(direction), Some(on_demand), Some(propagate), Some(confirm)) = (
                direction.upgrade(),
                on_demand.upgrade(),
                propagate.upgrade(),
                confirm.upgrade(),
            ) else {
                return;
            };
            Self {
                direction,
                on_demand,
                propagate,
                confirm,
                updating: updating.clone(),
            }
            .set(enabled, policy);
        })
    }
    pub(crate) fn on_changed(&self, callback: impl Fn(bool, Policy) + 'static) {
        let weak_direction = self.direction.downgrade();
        let weak_on_demand = self.on_demand.downgrade();
        let weak_propagate = self.propagate.downgrade();
        let weak_confirm = self.confirm.downgrade();
        let updating = self.updating.clone();
        let changed: Rc<dyn Fn()> = Rc::new(move || {
            if updating.get() {
                return;
            }
            let (Some(direction), Some(on_demand), Some(propagate), Some(confirm)) = (
                weak_direction.upgrade(),
                weak_on_demand.upgrade(),
                weak_propagate.upgrade(),
                weak_confirm.upgrade(),
            ) else {
                return;
            };
            let controls = Self {
                direction,
                on_demand,
                propagate,
                confirm,
                updating: updating.clone(),
            };
            let (on_demand, policy) = controls.values();
            callback(on_demand, policy);
        });
        let cb = changed.clone();
        self.direction.connect_selected_notify(move |_| cb());
        for row in [&self.on_demand, &self.propagate, &self.confirm] {
            let cb = changed.clone();
            row.connect_active_notify(move |_| cb());
        }
    }
}
