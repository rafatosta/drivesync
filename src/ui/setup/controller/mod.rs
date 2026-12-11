//! Coordinates setup state and services without reaching inside page widgets.
use super::{
    dialog::{Event, SetupDialog},
    models::{SetupState, Step},
};
use crate::{
    application::Context,
    services::{
        accounts,
        setup::{self, ConnectionMethod, RegisteredProvider},
    },
};
use adw::{gtk, prelude::*};
use drivesync_engine::{Account, Engine};
use gettextrs::gettext;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

pub(super) struct Controller {
    context: Context,
    separate_window: bool,
    // Retain routing infrastructure while its view is detached from the overlay.
    navigation: adw::NavigationView,
    toasts: adw::ToastOverlay,
    finishing: Cell<bool>,
    providers: Vec<RegisteredProvider>,
    state: RefCell<SetupState>,
    hold: RefCell<Option<gtk::gio::ApplicationHoldGuard>>,
    view: SetupDialog,
    remote_open_task: RefCell<Option<gtk::glib::JoinHandle<()>>>,
    remote_picker: RefCell<Option<crate::ui::components::remote_folder_picker::RemoteFolderPicker>>,
    #[cfg(test)]
    remote_fixture: Cell<bool>,
}
impl Controller {
    pub(crate) fn attach(
        context: &Context,
        navigation: &adw::NavigationView,
        toasts: &adw::ToastOverlay,
        account: Option<Account>,
    ) -> gtk::Window {
        Self::build(context, navigation, toasts, account).0
    }
    fn build(
        context: &Context,
        navigation: &adw::NavigationView,
        toasts: &adw::ToastOverlay,
        account: Option<Account>,
    ) -> (gtk::Window, Rc<Self>) {
        Self::build_mode(context, navigation, toasts, account, false)
    }
    /// Adds another account without replacing or hiding the primary window.
    pub(crate) fn attach_additional(
        context: &Context,
        navigation: &adw::NavigationView,
        toasts: &adw::ToastOverlay,
        account: Option<Account>,
    ) -> gtk::Window {
        Self::build_mode(context, navigation, toasts, account, true).0
    }
    fn build_mode(
        context: &Context,
        navigation: &adw::NavigationView,
        toasts: &adw::ToastOverlay,
        account: Option<Account>,
        separate_window: bool,
    ) -> (gtk::Window, Rc<Self>) {
        let providers = setup::list_providers();
        let parent = navigation
            .root()
            .and_downcast::<gtk::Window>()
            .expect("setup mounts in the application window");
        let window = if separate_window {
            let dialog = adw::Window::builder()
                .transient_for(&parent)
                .modal(false)
                .build();
            dialog.set_application(parent.application().as_ref());
            dialog.upcast::<gtk::Window>()
        } else {
            parent
        };
        let view = SetupDialog::new(&window, &providers);
        let mut state = SetupState::default();
        if let Some(account) = account {
            state.provider = providers.iter().find(|v| v.id == account.provider).cloned();
            state.account = Some(account);
            state.step = if state.authorized() {
                Step::Folders
            } else {
                Step::Connection
            };
        }
        let controller = Rc::new(Self {
            context: context.clone(),
            separate_window,
            navigation: navigation.clone(),
            toasts: toasts.clone(),
            finishing: Cell::new(false),
            providers,
            state: RefCell::new(state),
            hold: RefCell::new(None),
            view,
            remote_open_task: RefCell::new(None),
            remote_picker: RefCell::new(None),
            #[cfg(test)]
            remote_fixture: Cell::new(false),
        });
        let weak = Rc::downgrade(&controller);
        controller.view.on_event(Rc::new(move |event| {
            if let Some(controller) = weak.upgrade() {
                controller.handle(event);
            }
        }));
        let closing = controller.clone();
        window.connect_close_request(move |_| {
            if closing.state.borrow().closed {
                return gtk::glib::Propagation::Proceed;
            }
            closing.request_close();
            gtk::glib::Propagation::Stop
        });
        if separate_window {
            window
                .downcast_ref::<adw::Window>()
                .unwrap()
                .set_content(Some(controller.view.widget()));
        } else {
            toasts.set_child(Some(controller.view.widget()));
        }
        controller.render();
        (window, controller)
    }
    fn render(&self) {
        // Selection callbacks ignore notifications for the already selected provider.
        let state = self.state.borrow();
        self.view.render(&state);
    }
    fn engine(&self) -> Option<Engine> {
        self.context.engine.borrow().clone()
    }
    fn handle(self: &Rc<Self>, event: Event) {
        if self.state.borrow().closed || self.state.borrow().closing {
            return;
        }
        if matches!(event, Event::Connect) && self.state.borrow().signing_in {
            self.cancel_sign_in();
            return;
        }
        if self.state.borrow().busy && !matches!(event, Event::Copy) {
            return;
        }
        match event {
            Event::Provider(id, selected) => {
                if !selected {
                    let mut state = self.state.borrow_mut();
                    if state
                        .provider
                        .as_ref()
                        .is_some_and(|provider| provider.id == id)
                    {
                        state.provider = None;
                    }
                    drop(state);
                    self.render();
                    return;
                }
                // Ignore a selection notification caused by rendering the same value.
                if self
                    .state
                    .borrow()
                    .provider
                    .as_ref()
                    .is_some_and(|p| p.id == id)
                {
                    return;
                }
                if let Some(provider) = self.providers.iter().find(|v| v.id == id) {
                    self.state.borrow_mut().select_provider(provider.clone());
                }
            }
            Event::Preferences(on_demand, preferences) => {
                let mut state = self.state.borrow_mut();
                state.on_demand = on_demand;
                state.preferences = preferences;
            }
            Event::Nickname(text) => self.state.borrow_mut().account_nickname = text,
            Event::Back => self.state.borrow_mut().back(),
            Event::Continue => {
                if !self.state.borrow().can_continue() {
                    return;
                }
                let step = self.state.borrow().step;
                match step {
                    Step::Provider => self.state.borrow_mut().step = Step::Connection,
                    Step::Connection => self.state.borrow_mut().step = Step::Folders,
                    Step::Folders => self.state.borrow_mut().step = Step::Preferences,
                    Step::Preferences => {
                        self.review();
                        return;
                    }
                    Step::Review => (),
                }
            }
            Event::Finish => {
                self.finish_setup();
                return;
            }
            Event::CreateCredentials => {
                self.create_credentials();
                return;
            }
            Event::ImportCredentials => {
                self.import_credentials();
                return;
            }
            Event::Connect => {
                self.connect();
                return;
            }
            Event::Copy => {
                if let Some(url) = &self.state.borrow().authorization_url {
                    self.view.copy_authorization_url(url);
                }
            }
            Event::ChooseRemote => {
                self.choose_remote();
                return;
            }
            Event::ChooseLocal => {
                self.choose_local();
                return;
            }
            Event::Disconnect => {
                self.disconnect();
                return;
            }
        }
        self.render();
    }
    #[cfg(test)]
    pub(super) fn with_local_choice(
        context: &Context,
        navigation: &adw::NavigationView,
        toasts: &adw::ToastOverlay,
        account: Account,
        uri: String,
    ) -> gtk::Window {
        let separate = navigation
            .root()
            .is_some_and(|root| root.widget_name() == "drivesync-dashboard");
        let (window, owner) =
            Self::build_mode(context, navigation, toasts, Some(account), separate);
        owner.state.borrow_mut().draft.local_uri = Some(uri);
        owner.remote_fixture.set(true);
        owner.render();
        window.present();
        window
    }
    #[cfg(test)]
    pub(super) fn with_completed_account(
        context: &Context,
        navigation: &adw::NavigationView,
        toasts: &adw::ToastOverlay,
        account: Account,
    ) -> gtk::Window {
        let (window, owner) = Self::build(context, navigation, toasts, None);
        window.present();
        gtk::glib::spawn_future_local(async move {
            let result = Ok(drivesync_engine::FinishGoogleSignInResult {
                account,
                created: false,
            });
            assert!(owner.preserve_completed_account(&result).await);
        });
        window
    }
    #[cfg(test)]
    pub(super) fn closing_with_late_account(
        context: &Context,
        navigation: &adw::NavigationView,
        toasts: &adw::ToastOverlay,
        account: Account,
    ) -> gtk::Window {
        let (window, owner) = Self::build(context, navigation, toasts, None);
        window.present();
        owner.state.borrow_mut().signing_in = true;
        owner.request_close();
        assert!(
            window.is_visible(),
            "close must wait for the authentication result"
        );
        owner.finish_connection(
            Ok(drivesync_engine::FinishGoogleSignInResult {
                account,
                created: true,
            }),
            0,
        );
        owner.finish_close_if_idle();
        window
    }
}

mod completion;
mod connection;
mod folders;
