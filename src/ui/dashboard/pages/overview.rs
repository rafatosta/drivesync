//! Account dashboard for browsing saved local and remote folder choices.
use super::sidebar::AccountSidebar;
use crate::application::Context;
use crate::ui::components::folder_shortcuts::FolderShortcuts;
use adw::{gtk, prelude::*};
use drivesync_engine::{Account, ListAccountsRequest};
use gettextrs::gettext;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

pub(crate) fn build(context: &Context, navigation: &adw::NavigationView) -> adw::NavigationPage {
    build_with_accounts(context, navigation, Vec::new())
}
fn build_with_accounts(
    context: &Context,
    navigation: &adw::NavigationView,
    accounts: Vec<drivesync_engine::Account>,
) -> adw::NavigationPage {
    let split = adw::OverlaySplitView::builder()
        .min_sidebar_width(240.0)
        .max_sidebar_width(320.0)
        .sidebar_width_fraction(0.3)
        .build();
    split.set_widget_name("dashboard-split");
    let feedback = gtk::Label::builder()
        .wrap(true)
        .margin_start(12)
        .margin_end(12)
        .build();
    feedback.set_widget_name("dashboard-accounts-feedback");
    let sidebar = AccountSidebar::new().with_menu({
        let context = context.clone();
        let navigation = navigation.downgrade();
        let feedback = feedback.downgrade();
        move |account| super::account_menu::build(&context, &navigation, &feedback, account)
    });
    let toolbar = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    header.set_show_back_button(false);
    header.set_title_widget(Some(&adw::WindowTitle::new("DriveSync", "")));
    header.pack_start(&crate::ui::components::main_menu::add_account_button());
    header.pack_end(&crate::ui::components::main_menu::button());
    toolbar.add_top_bar(&header);
    let body = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let home_list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .css_classes(["navigation-sidebar"])
        .build();
    let home_row = adw::ActionRow::builder()
        .title(gettext("Home"))
        .activatable(true)
        .build();
    home_row.add_prefix(&gtk::Image::from_icon_name("go-home-symbolic"));
    home_list.append(&home_row);
    home_list.select_row(Some(&home_row));
    home_list.set_widget_name("dashboard-home-navigation");
    body.append(&home_list);
    body.append(&sidebar.heading);
    body.append(&sidebar.list);
    body.append(&feedback);
    toolbar.set_content(Some(
        &gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&body)
            .build(),
    ));
    let version = gtk::Label::builder()
        .label(crate::core::build_info::VERSION)
        .tooltip_text(format!(
            "Source revision: {}",
            crate::core::build_info::REVISION
        ))
        .css_classes(["dim-label", "caption"])
        .selectable(true)
        .ellipsize(gtk::pango::EllipsizeMode::Middle)
        .margin_top(12)
        .margin_bottom(12)
        .margin_start(12)
        .margin_end(12)
        .build();
    version.set_widget_name("dashboard-build-version");
    toolbar.add_bottom_bar(&version);
    split.set_sidebar(Some(&adw::NavigationPage::new(&toolbar, "DriveSync")));

    let content = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    split
        .bind_property("collapsed", &header, "show-back-button")
        .sync_create()
        .build();
    let title = adw::WindowTitle::new("DriveSync", "");
    title.set_widget_name("dashboard-account-title");
    header.set_title_widget(Some(&title));
    let toggle = gtk::ToggleButton::builder()
        .icon_name("adw-sidebar-symbolic")
        .tooltip_text(gettext("Toggle sidebar"))
        .css_classes(["flat"])
        .build();
    toggle.set_widget_name("dashboard-sidebar-toggle");
    split
        .bind_property("show-sidebar", &toggle, "active")
        .bidirectional()
        .sync_create()
        .build();
    header.pack_start(&toggle);
    content.add_top_bar(&header);
    let activity_data = Rc::new(RefCell::new(
        crate::ui::dashboard::sync::public::ActivitiesTracker::default(),
    ));
    let synchronization = super::synchronization::SynchronizationView::new(activity_data.clone());
    let history_split = adw::OverlaySplitView::builder()
        .sidebar_position(gtk::PackType::End)
        .min_sidebar_width(280.0)
        .max_sidebar_width(360.0)
        .show_sidebar(crate::services::preferences::Preferences::load().activity_sidebar_visible)
        .build();
    history_split.set_widget_name("dashboard-activity-split");
    let activities = gtk::ToggleButton::builder()
        .icon_name("document-open-recent-symbolic")
        .tooltip_text(gettextrs::gettext("Recent activity"))
        .build();
    activities.set_widget_name("dashboard-activity-toggle");
    history_split
        .bind_property("show-sidebar", &activities, "active")
        .bidirectional()
        .sync_create()
        .build();
    header.pack_end(&activities);
    header.pack_end(&synchronization.problem_indicator);
    synchronization.history.use_sidebar_style();
    synchronization
        .history_visible
        .set(history_split.shows_sidebar());
    history_split.connect_show_sidebar_notify({
        let visible = synchronization.history_visible.clone();
        move |split| {
            visible.set(split.shows_sidebar());
            let mut preferences = crate::services::preferences::Preferences::load();
            preferences.activity_sidebar_visible = split.shows_sidebar();
            if let Err(error) = preferences.save() {
                gtk::glib::g_warning!(
                    "DriveSync",
                    "Cannot save activity sidebar preference: {error}"
                );
            }
        }
    });
    let history_toolbar = adw::ToolbarView::new();
    let history_header = adw::HeaderBar::new();
    history_header.set_show_back_button(false);
    history_header.set_title_widget(Some(&adw::WindowTitle::new(
        &gettextrs::gettext("Recent activity"),
        "",
    )));
    history_toolbar.add_top_bar(&history_header);
    let history_body = gtk::Box::new(gtk::Orientation::Vertical, 0);
    history_body.append(&synchronization.history.widget);
    history_toolbar.set_content(Some(
        &gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&history_body)
            .build(),
    ));
    history_split.set_sidebar(Some(&history_toolbar));
    let history_breakpoint = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
        adw::BreakpointConditionLengthType::MaxWidth,
        800.0,
        adw::LengthUnit::Sp,
    ));
    history_breakpoint.add_setter(&history_split, "collapsed", Some(&true.to_value()));
    let history_bin = adw::BreakpointBin::new();
    history_bin.set_child(Some(&history_split));
    history_bin.add_breakpoint(history_breakpoint);
    let pages = gtk::Stack::new();
    let home = super::home::build(context, navigation, activity_data, {
        let sidebar = sidebar.downgrade();
        move |id| {
            if let Some(sidebar) = sidebar.upgrade() {
                sidebar.select_id(id);
            }
        }
    });
    let folder_shortcuts = FolderShortcuts::new();
    let account_page = gtk::Box::new(gtk::Orientation::Vertical, 24);
    account_page.append(&folder_shortcuts.widget);
    account_page.append(&synchronization.widget);
    pages.add_named(&home.widget, Some("home"));
    pages.add_named(&account_page, Some("account"));
    pages.set_visible_child_name("home");
    let dashboard = adw::Clamp::builder()
        .margin_top(24)
        .margin_bottom(24)
        .margin_start(16)
        .margin_end(16)
        .valign(gtk::Align::Start)
        .child(&pages)
        .build();
    dashboard.set_widget_name("dashboard-content");
    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&dashboard)
        .build();
    content.set_content(Some(&scroll));
    history_split.set_content(Some(&content));
    split.set_content(Some(&adw::NavigationPage::new(&history_bin, "DriveSync")));
    let show_account = Rc::new({
        let context = context.clone();
        let synchronization = synchronization.clone();
        let navigation = navigation.downgrade();
        let title = title.downgrade();
        let pages = pages.downgrade();
        let folder_shortcuts = folder_shortcuts.clone();
        move |account: Option<&Account>| {
            folder_shortcuts.set_account(account);
            if let Some(navigation) = navigation.upgrade() {
                synchronization.select(&context, &navigation, account);
            }
            if let Some(pages) = pages.upgrade() {
                pages.set_visible_child_name(if account.is_some() { "account" } else { "home" });
            }
            if let Some(title) = title.upgrade() {
                title.set_title(
                    account
                        .and_then(|a| a.display_name.as_deref().or(a.email.as_deref()))
                        .unwrap_or("DriveSync"),
                );
                title.set_subtitle(account.and_then(|a| a.email.as_deref()).unwrap_or(""));
            }
        }
    });
    let pending = Rc::new(RefCell::new(None::<Account>));
    let start_opacity = Rc::new(Cell::new(1.0));
    let animation = adw::TimedAnimation::new(
        &content,
        0.0,
        1.0,
        240,
        adw::CallbackAnimationTarget::new({
            let pending = pending.clone();
            let start_opacity = start_opacity.clone();
            let show_account = show_account.clone();
            let title = title.downgrade();
            let scroll = scroll.downgrade();
            move |progress| {
                let opacity = if progress < 0.5 {
                    start_opacity.get() * (1.0 - 2.0 * progress)
                } else {
                    if let Some(account) = pending.borrow_mut().take() {
                        show_account(Some(&account));
                    }
                    2.0 * progress - 1.0
                };
                if let (Some(title), Some(scroll)) = (title.upgrade(), scroll.upgrade()) {
                    title.set_opacity(opacity);
                    scroll.set_opacity(opacity);
                }
            }
        }),
    );
    animation.set_easing(adw::Easing::Linear);
    let selected = RefCell::new(None);
    sidebar.on_selected({
        let title = title.downgrade();
        let home_list = home_list.downgrade();
        let show_account = show_account.clone();
        move |account| {
            if let Some(home_list) = home_list.upgrade() {
                if account.is_some() {
                    home_list.unselect_all();
                } else if home_list.selected_row().is_none() {
                    home_list.select_row(home_list.row_at_index(0).as_ref());
                }
            }
            let id = account.as_ref().map(|account| account.id.clone());
            let previous = selected.replace(id.clone());
            let animate = previous.is_some() && id.is_some() && previous != id;
            if let Some(account) = account.as_ref() {
                if pending.borrow().is_some() {
                    pending.replace(Some(account.clone()));
                    return;
                }
                if animate {
                    start_opacity.set(title.upgrade().map_or(1.0, |title| title.opacity()));
                    animation.reset();
                    pending.replace(Some(account.clone()));
                    animation.play();
                    return;
                }
            } else {
                pending.take();
                animation.skip();
            }
            show_account(account.as_ref());
        }
    });
    home_list.connect_row_selected({
        let sidebar = sidebar.downgrade();
        let show_account = show_account.clone();
        move |_, row| {
            if row.is_some() {
                if let Some(sidebar) = sidebar.upgrade() {
                    sidebar.list.unselect_all();
                }
                show_account(None);
            }
        }
    });
    home_list.connect_row_activated({
        let split = split.downgrade();
        move |_, _| {
            if let Some(split) = split.upgrade() {
                if split.is_collapsed() {
                    split.set_show_sidebar(false);
                }
            }
        }
    });
    if !accounts.is_empty() {
        (home.set_accounts)(accounts.clone());
    } else if context.engine.borrow().is_none() {
        (home.set_unavailable)();
    }
    synchronization.set_accounts(context, navigation, &accounts);
    synchronization.select(context, navigation, None);
    sidebar.set_accounts(accounts);
    sidebar.list.connect_row_activated({
        let split = split.downgrade();
        move |_, _| {
            if let Some(split) = split.upgrade() {
                if split.is_collapsed() {
                    split.set_show_sidebar(false);
                }
            }
        }
    });
    let generation = Rc::new(Cell::new(0_u64));
    let refresh: Rc<dyn Fn()> = Rc::new({
        let context = context.clone();
        let synchronization = synchronization.clone();
        let navigation = navigation.downgrade();
        let sidebar = sidebar.downgrade();
        let feedback = feedback.downgrade();
        let set_accounts = home.set_accounts.clone();
        let set_unavailable = home.set_unavailable.clone();
        move || {
            let (Some(sidebar), Some(engine)) =
                (sidebar.upgrade(), context.engine.borrow().clone())
            else {
                return;
            };
            let request = generation.get().wrapping_add(1);
            generation.set(request);
            let generation = generation.clone();
            let feedback = feedback.clone();
            let set_accounts = set_accounts.clone();
            let set_unavailable = set_unavailable.clone();
            let synchronization = synchronization.clone();
            let navigation = navigation.clone();
            let context = context.clone();
            gtk::glib::spawn_future_local(async move {
                let result = engine
                    .list_accounts(ListAccountsRequest { provider: None })
                    .await;
                if generation.get() != request {
                    return;
                }
                match result {
                    Ok(result) => {
                        if let Some(navigation) = navigation.upgrade() {
                            synchronization.set_accounts(&context, &navigation, &result.accounts);
                        }
                        set_accounts(result.accounts.clone());
                        sidebar.set_accounts(result.accounts);
                        if let Some(label) = feedback.upgrade() {
                            label.set_label("");
                        }
                    }
                    Err(error) => {
                        set_unavailable();
                        if let Some(label) = feedback.upgrade() {
                            label.set_label(&crate::core::messages::engine_error(&error));
                        }
                    }
                }
            });
        }
    });
    sidebar.list.connect_map({
        let refresh = refresh.clone();
        move |_| refresh()
    });
    let group = gtk::gio::SimpleActionGroup::new();
    let action = gtk::gio::SimpleAction::new("refresh", None);
    action.connect_activate(move |_, _| refresh());
    group.add_action(&action);
    navigation.insert_action_group("dashboard", Some(&group));
    let breakpoint = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
        adw::BreakpointConditionLengthType::MaxWidth,
        660.0,
        adw::LengthUnit::Sp,
    ));
    breakpoint.add_setter(&split, "collapsed", Some(&true.to_value()));
    let bin = adw::BreakpointBin::new();
    bin.set_size_request(320, 320);
    bin.set_child(Some(&split));
    bin.add_breakpoint(breakpoint);
    adw::NavigationPage::new(&bin, "DriveSync")
}

#[cfg(test)]
pub(crate) fn fixture(
    navigation: &adw::NavigationView,
    account: &drivesync_engine::Account,
) -> adw::NavigationPage {
    super::sidebar::exercise(account);
    let mut work = account.clone();
    work.id = drivesync_engine::AccountId("work-fixture".into());
    work.display_name = Some("Work".into());
    work.email = Some("work@example.invalid".into());
    let page = build_with_accounts(&Context::default(), navigation, vec![account.clone(), work]);
    fn find(widget: &gtk::Widget) -> Option<gtk::ListBox> {
        if widget.widget_name() == "dashboard-accounts" {
            return widget.clone().downcast().ok();
        }
        let mut child = widget.first_child();
        while let Some(widget) = child {
            if let Some(list) = find(&widget) {
                return Some(list);
            }
            child = widget.next_sibling();
        }
        None
    }
    let accounts = find(page.upcast_ref()).unwrap();
    accounts.select_row(accounts.row_at_index(0).as_ref());
    page
}

#[cfg(test)]
mod activity_tests {
    use super::*;

    fn find(widget: &gtk::Widget, name: &str) -> Option<gtk::Widget> {
        if widget.widget_name() == name {
            return Some(widget.clone());
        }
        let mut child = widget.first_child();
        while let Some(widget) = child {
            if let Some(found) = find(&widget, name) {
                return Some(found);
            }
            child = widget.next_sibling();
        }
        None
    }

    #[test]
    #[ignore = "requires an isolated GTK display"]
    fn home_and_account_navigation() {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        adw::init().unwrap();
        let account = drivesync_engine::Account {
            id: drivesync_engine::AccountId("home-fixture".into()),
            provider: drivesync_engine::ProviderId("google".into()),
            provider_user_id: "fixture".into(),
            display_name: Some("Fixture".into()),
            email: None,
            state: drivesync_engine::AccountState::Connected,
            created_at: drivesync_engine::Timestamp { unix_millis: 0 },
            updated_at: drivesync_engine::Timestamp { unix_millis: 0 },
        };
        let navigation = adw::NavigationView::new();
        let mut second = account.clone();
        second.id = drivesync_engine::AccountId("home-second".into());
        second.provider_user_id = "second-fixture".into();
        second.display_name = Some("Second".into());
        let directory = std::env::temp_dir().join(format!(
            "drivesync-home-{}",
            gtk::glib::uuid_string_random()
        ));
        std::fs::create_dir(&directory).unwrap();
        std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o700)).unwrap();
        let mut records = serde_json::Map::new();
        for account in [&account, &second] {
            records.insert(account.id.0.clone(), serde_json::json!({"account": account, "key": format!("google:{}:fixture", account.id.0)}));
        }
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(directory.join("accounts.json"))
            .unwrap();
        serde_json::to_writer(file, &serde_json::json!({"version": 1, "application": "com.rtosta.DriveSync.Fixture", "records": records, "intent": null})).unwrap();
        gtk::glib::MainContext::default().block_on(async {
            let engine = drivesync_engine::Engine::open(drivesync_engine::EngineConfig {
                data_directory: directory,
                application_id: "com.rtosta.DriveSync.Fixture".into(),
                google_oauth_file: None,
            })
            .await
            .unwrap();
            let context = Context::default();
            context.engine.replace(Some(engine));
            let page = build_with_accounts(&context, &navigation, vec![account, second]);
            navigation.add(&page);
            let window = gtk::Window::builder().child(&navigation).build();
            let accounts = find(page.upcast_ref(), "dashboard-accounts")
                .unwrap()
                .downcast::<gtk::ListBox>()
                .unwrap();
            let home = find(page.upcast_ref(), "dashboard-home-navigation")
                .unwrap()
                .downcast::<gtk::ListBox>()
                .unwrap();
            let title = find(page.upcast_ref(), "dashboard-account-title")
                .unwrap()
                .downcast::<adw::WindowTitle>()
                .unwrap();
            let body = accounts.parent().unwrap();
            let mut names = Vec::new();
            let mut child = body.first_child();
            while let Some(widget) = child {
                names.push(widget.widget_name().to_string());
                child = widget.next_sibling();
            }
            assert_eq!(
                names,
                [
                    "dashboard-home-navigation",
                    "dashboard-accounts-heading",
                    "dashboard-accounts",
                    "dashboard-accounts-feedback"
                ]
            );
            assert!(accounts.selected_row().is_none());
            assert!(home.selected_row().is_some());
            let health_list = find(page.upcast_ref(), "account-health-list")
                .unwrap()
                .downcast::<gtk::ListBox>()
                .unwrap();
            let content = find(page.upcast_ref(), "dashboard-content")
                .unwrap()
                .downcast::<adw::Clamp>()
                .unwrap();
            let stack = content.child().unwrap().downcast::<gtk::Stack>().unwrap();
            health_list
                .emit_by_name::<()>("row-activated", &[&health_list.row_at_index(0).unwrap()]);
            assert_eq!(accounts.selected_row().unwrap().index(), 0);
            assert!(home.selected_row().is_none());
            assert_eq!(title.title(), "Fixture");
            assert_eq!(stack.visible_child_name().as_deref(), Some("account"));
            home.select_row(home.row_at_index(0).as_ref());
            health_list
                .emit_by_name::<()>("row-activated", &[&health_list.row_at_index(1).unwrap()]);
            assert_eq!(accounts.selected_row().unwrap().index(), 1);
            assert_eq!(title.title(), "Second");
            assert_eq!(stack.visible_child_name().as_deref(), Some("account"));
            home.select_row(home.row_at_index(0).as_ref());
            accounts.select_row(accounts.row_at_index(0).as_ref());
            assert!(home.selected_row().is_none());
            assert_eq!(title.title(), "Fixture");
            home.select_row(home.row_at_index(0).as_ref());
            assert!(accounts.selected_row().is_none());
            assert_eq!(title.title(), "DriveSync");
            assert_eq!(stack.visible_child_name().as_deref(), Some("home"));
            window.close();
        });
    }

    #[test]
    #[ignore = "requires an isolated GTK display and XDG configuration"]
    fn activity_sidebar_toggle_and_preference() {
        adw::init().unwrap();
        let navigation = adw::NavigationView::new();
        let page = build(&Context::default(), &navigation);
        let split = find(page.upcast_ref(), "dashboard-activity-split")
            .unwrap()
            .downcast::<adw::OverlaySplitView>()
            .unwrap();
        let toggle = find(page.upcast_ref(), "dashboard-activity-toggle")
            .unwrap()
            .downcast::<gtk::ToggleButton>()
            .unwrap();
        assert_eq!(split.sidebar_position(), gtk::PackType::End);
        toggle.set_active(true);
        assert!(split.shows_sidebar());
        assert!(crate::services::preferences::Preferences::load().activity_sidebar_visible);
        split.set_show_sidebar(false);
        assert!(!toggle.is_active());
        assert!(!crate::services::preferences::Preferences::load().activity_sidebar_visible);
        assert!(find(page.upcast_ref(), "dashboard-content").is_some());
        navigation.add(&page);
        let window = gtk::Window::builder()
            .child(&navigation)
            .default_width(1400)
            .default_height(720)
            .build();
        window.present();
        gtk::glib::MainContext::default().block_on(async {
            gtk::glib::timeout_future(std::time::Duration::from_millis(100)).await;
            navigation.allocate(1400, 720, -1, None);
            assert!(!split.is_collapsed());
            navigation.allocate(600, 720, -1, None);
            assert!(split.is_collapsed());
        });
        window.close();
    }
}
