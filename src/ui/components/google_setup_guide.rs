//! Shared, session-only onboarding acknowledgement. Never accepts Google's terms.
use adw::{gtk, prelude::*};
use gettextrs::gettext;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

pub(crate) struct GoogleSetupGuide {
    root: gtk::Box,
    handle: GuideHandle,
}
#[derive(Clone)]
pub(crate) struct GuideHandle(Rc<State>);
struct State {
    read: gtk::glib::WeakRef<gtk::CheckButton>,
    enabled: Cell<bool>,
    buttons: RefCell<Vec<gtk::glib::WeakRef<gtk::Button>>>,
}
impl GuideHandle {
    pub(crate) fn confirmed(&self) -> bool {
        self.0.read.upgrade().is_some_and(|read| read.is_active())
    }
    pub(crate) fn set_enabled(&self, enabled: bool) {
        self.0.enabled.set(enabled);
        if let Some(read) = self.0.read.upgrade() {
            read.set_sensitive(enabled);
        }
        self.refresh();
    }
    fn refresh(&self) {
        let ready = self.0.enabled.get() && self.confirmed();
        for button in self
            .0
            .buttons
            .borrow()
            .iter()
            .filter_map(|weak| weak.upgrade())
        {
            button.set_sensitive(ready);
        }
    }
}
impl GoogleSetupGuide {
    pub(crate) fn new() -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
        root.set_widget_name("google-setup-guide");
        let title = gtk::Label::builder()
            .label(gettext("Before connecting your account"))
            .xalign(0.0)
            .css_classes(["heading"])
            .build();
        root.append(&title);
        for text in [
            gettext("1. Create personal credentials with the Google account you want to sync. Choose Desktop app and download the JSON before closing Google's dialog. Each account needs its own credentials."),
            gettext("2. In the same project, open Google Drive API and click Enable if it is disabled. Creating credentials does not guarantee the API is enabled."),
            gettext("3. Import the JSON here. Google authorization will open automatically in your system browser. Choose the same account and review the requested permissions."),
            gettext("4. Return to DriveSync and choose your remote and local folders. If you already have personal credentials, reuse your JSON; you do not need another project."),
        ] {
            root.append(&gtk::Label::builder().label(text).wrap(true).xalign(0.0).max_width_chars(65).build());
        }
        let links = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .row_spacing(4)
            .column_spacing(8)
            .build();
        links.insert(&gtk::LinkButton::with_label(
            "https://console.cloud.google.com/auth/overview/personal?clientType=desktop&apis=drive.googleapis.com&projectName=DriveSync&clientName=DriveSync&isAgent=false",
            &gettext("Open personal credential setup")), -1);
        links.insert(
            &gtk::LinkButton::with_label(
                "https://console.cloud.google.com/apis/library/drive.googleapis.com",
                &gettext("Open Google Drive API"),
            ),
            -1,
        );
        root.append(&links);
        let read = gtk::CheckButton::with_label(&gettext("I have read the steps"));
        read.set_widget_name("google-setup-guide-read");
        root.append(&read);
        let handle = GuideHandle(Rc::new(State {
            read: read.downgrade(),
            enabled: Cell::new(true),
            buttons: RefCell::default(),
        }));
        let changing = handle.clone();
        read.connect_toggled(move |_| changing.refresh());
        Self { root, handle }
    }
    pub(crate) fn widget(&self) -> &gtk::Box {
        &self.root
    }
    pub(crate) fn handle(&self) -> GuideHandle {
        self.handle.clone()
    }
    pub(crate) fn gate(&self, button: &gtk::Button) {
        self.handle.0.buttons.borrow_mut().push(button.downgrade());
        self.handle.refresh();
    }
}
