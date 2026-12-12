//! Dialog composition. Controllers see semantic events and render state only.
use super::{
    models::{SetupState, Step},
    pages::*,
};
use crate::services::setup::{self, RegisteredProvider};
use adw::{gtk, prelude::*};
use drivesync_engine::ProviderId;
use std::rc::Rc;

pub(super) enum Event {
    Provider(ProviderId, bool),
    Preferences(bool, drivesync_engine::SynchronizationPreferences),
    Back,
    Continue,
    Finish,
    Nickname(String),
    Connect,
    CreateCredentials,
    ImportCredentials,
    Copy,
    ChooseLocal,
    ChooseRemote,
    Disconnect,
}
/// Owns presentation widgets privately; the window is weak to permit dismissal
/// while engine operations are still completing.
pub(super) struct SetupDialog {
    window: gtk::glib::WeakRef<gtk::Window>,
    root: adw::ToolbarView,
    stack: gtk::Stack,
    title: adw::WindowTitle,
    back: gtk::Button,
    next: gtk::Button,
    disconnect: gtk::Button,
    actions: gtk::Box,
    feedback: gtk::Label,
    provider: ProviderPage,
    connection: ConnectionPage,
    folders: FolderSelectionPage,
    review: ReviewPage,
    preferences: PreferencesPage,
}
impl SetupDialog {
    pub(crate) fn new(window: &gtk::Window, providers: &[RegisteredProvider]) -> Self {
        window.set_title(Some(&gettextrs::gettext("Set up account")));
        window.set_default_size(1000, 720);
        let css = gtk::CssProvider::new();
        css.load_from_string(include_str!("style.css"));
        gtk::style_context_add_provider_for_display(
            &gtk::prelude::WidgetExt::display(window),
            &css,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
        window.connect_destroy(move |window| {
            gtk::style_context_remove_provider_for_display(
                &gtk::prelude::WidgetExt::display(window),
                &css,
            )
        });
        window.set_widget_name("drivesync-account-setup");
        let toolbar = adw::ToolbarView::new();
        // Keep the setup minimum local to its content when the main window is reused.
        toolbar.set_size_request(900, 720);
        let header = adw::HeaderBar::new();
        let title = adw::WindowTitle::new("DriveSync", "");
        header.set_title_widget(Some(&title));
        let back = gtk::Button::from_icon_name("go-previous-symbolic");
        back.set_widget_name("setup-back");
        back.set_tooltip_text(Some(&gettextrs::gettext("Back")));
        header.pack_start(&back);
        toolbar.add_top_bar(&header);
        let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
        let stack = gtk::Stack::builder()
            .vexpand(true)
            .hhomogeneous(false)
            .vhomogeneous(false)
            .transition_type(gtk::StackTransitionType::Crossfade)
            .transition_duration(180)
            .build();
        let provider = ProviderPage::new(providers);
        let connection = ConnectionPage::new();
        let folders = FolderSelectionPage::new();
        let review = ReviewPage::new();
        let preferences = PreferencesPage::new();
        let preferences_scroll = crate::ui::scroll(preferences.widget(), 680);
        preferences_scroll.set_hscrollbar_policy(gtk::PolicyType::Never);
        stack.add_named(&preferences_scroll, Some("preferences"));
        stack.add_named(provider.widget(), Some("provider"));
        let connection_scroll = crate::ui::scroll(connection.widget(), 680);
        connection_scroll.set_hscrollbar_policy(gtk::PolicyType::Never);
        stack.add_named(&connection_scroll, Some("connection"));
        let configuration_scroll = crate::ui::scroll(folders.widget(), 680);
        configuration_scroll.set_hscrollbar_policy(gtk::PolicyType::Never);
        configuration_scroll.set_widget_name("setup-folders-scroll");
        stack.add_named(&configuration_scroll, Some("folders"));
        let review_scroll = crate::ui::scroll(review.widget(), 680);
        review_scroll.set_hscrollbar_policy(gtk::PolicyType::Never);
        review_scroll.set_widget_name("setup-review-scroll");
        stack.add_named(&review_scroll, Some("review"));
        body.append(&stack);
        let feedback = gtk::Label::builder()
            .wrap(true)
            .selectable(true)
            .margin_start(24)
            .margin_end(24)
            .build();
        feedback.set_widget_name("setup-feedback");
        body.append(&feedback);
        let next = gtk::Button::builder()
            .label(gettextrs::gettext("Continue"))
            .width_request(100)
            .css_classes(["suggested-action"])
            .build();
        next.set_widget_name("setup-continue");
        let disconnect = gtk::Button::builder()
            .label(gettextrs::gettext("Cancel"))
            .width_request(100)
            .build();
        disconnect.set_widget_name("setup-disconnect");
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        actions.set_halign(gtk::Align::End);
        actions.set_margin_start(24);
        actions.set_margin_end(24);
        actions.set_margin_bottom(24);
        actions.append(&disconnect);
        actions.append(&next);
        body.append(&actions);
        toolbar.set_content(Some(&body));
        Self {
            root: toolbar,
            window: window.downgrade(),
            stack,
            title,
            back,
            next,
            disconnect,
            actions,
            feedback,
            provider,
            connection,
            folders,
            review,
            preferences,
        }
    }
    pub(crate) fn widget(&self) -> &adw::ToolbarView {
        &self.root
    }
    pub(crate) fn window(&self) -> Option<gtk::Window> {
        self.window.upgrade()
    }
    pub(crate) fn on_event(&self, callback: Rc<dyn Fn(Event)>) {
        let cb = callback.clone();
        self.provider.on_selected(Rc::new(move |id, selected| {
            cb(Event::Provider(id, selected))
        }));
        let cb = callback.clone();
        self.folders
            .on_nickname(move |text| cb(Event::Nickname(text)));
        let cb = callback.clone();
        self.preferences
            .on_changed(move |on_demand, policy| cb(Event::Preferences(on_demand, policy)));
        let cb = callback.clone();
        self.review.on_finish(move || cb(Event::Finish));
        let cb = callback.clone();
        self.back.connect_clicked(move |_| cb(Event::Back));
        let cb = callback.clone();
        self.next.connect_clicked(move |_| cb(Event::Continue));
        let cb = callback.clone();
        self.connection.on_connect(move || cb(Event::Connect));
        let cb = callback.clone();
        self.connection.on_copy(move || cb(Event::Copy));
        let cb = callback.clone();
        self.connection
            .on_create(move || cb(Event::CreateCredentials));
        let cb = callback.clone();
        self.connection
            .on_import(move || cb(Event::ImportCredentials));
        let cb = callback.clone();
        self.folders.on_choose(move || cb(Event::ChooseLocal));
        let cb = callback.clone();
        self.folders
            .on_choose_remote(move || cb(Event::ChooseRemote));
        self.disconnect
            .connect_clicked(move |_| callback(Event::Disconnect));
    }
    pub(crate) fn render(&self, state: &SetupState) {
        self.stack.set_visible_child_name(state.step.name());
        self.title.set_subtitle(
            &if matches!(state.step, Step::Provider | Step::Connection) {
                String::new()
            } else {
                state.step.title()
            },
        );
        self.back.set_visible(state.step != Step::Provider);
        self.back.set_sensitive(!state.busy);
        self.next.set_visible(
            state.step != Step::Review && (state.step != Step::Connection || state.authorized()),
        );
        self.next.set_sensitive(state.can_continue());
        self.disconnect.set_visible(state.account.is_some());
        self.disconnect.set_sensitive(!state.busy);
        self.actions.set_halign(if state.step == Step::Review {
            gtk::Align::Start
        } else {
            gtk::Align::End
        });
        self.feedback.set_label(&state.feedback);
        self.feedback.set_visible(!state.feedback.is_empty());
        self.provider
            .set_selected(state.provider.as_ref().map(|v| &v.id), !state.busy);
        let provider = state
            .provider
            .as_ref()
            .map(|v| v.name.as_str())
            .unwrap_or("");
        let account = state.account.as_ref().map(|v| {
            v.email
                .as_deref()
                .or(v.display_name.as_deref())
                .unwrap_or(&v.provider_user_id)
        });
        self.connection.update(
            state.provider.as_ref(),
            account.filter(|_| state.authorized() || state.remote_authorization_required),
            state.busy,
            state.signing_in && !state.closing,
            state.authorization_url.is_some(),
            state.remote_authorization_required,
        );
        let path = state.draft.local_uri.as_deref().map(setup::display_path);
        let remote = state.remote_path();
        self.folders.update(
            path.as_deref(),
            remote.as_deref(),
            &state.account_nickname,
            !state.busy && state.authorized(),
        );
        let nickname = state.account_nickname.trim();
        let review_account = if nickname.is_empty() {
            account.unwrap_or("").to_owned()
        } else {
            format!("{nickname} · {}", account.unwrap_or(""))
        };
        self.preferences
            .update(state.on_demand, state.preferences, !state.busy);
        self.review.update(
            provider,
            &review_account,
            path.as_deref().unwrap_or(""),
            remote.as_deref().unwrap_or(""),
            state.can_finish(),
            (state.on_demand, state.preferences),
        );
    }
    pub(crate) fn copy_authorization_url(&self, url: &str) {
        if let Some(window) = self.window() {
            window.clipboard().set_text(url);
        }
    }
}
