//! Account dashboard for browsing saved local and remote folder choices.
mod account_menu;
mod sidebar;
use crate::application::Context;
use adw::{gtk, prelude::*};
use drivesync_engine::{Account, ListAccountsRequest};
use gettextrs::gettext;
use sidebar::AccountSidebar;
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
        move |account| account_menu::build(&context, &navigation, &feedback, account)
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
    let shortcuts = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    shortcuts.append(&crate::ui::components::main_menu::add_account_button());
    shortcuts.append(&crate::ui::components::main_menu::button());
    split
        .bind_property("show-sidebar", &shortcuts, "visible")
        .invert_boolean()
        .sync_create()
        .build();
    header.pack_start(&shortcuts);
    content.add_top_bar(&header);
    let activity_data = Rc::new(RefCell::new(
        crate::ui::dashboard::presentation::activities::ActivitiesTracker::default(),
    ));
    let synchronization =
        super::pages::synchronization::SynchronizationView::new(activity_data.clone());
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
    let home = super::pages::home::build(context, navigation, activity_data, {
        let sidebar = sidebar.downgrade();
        move |id| {
            if let Some(sidebar) = sidebar.upgrade() {
                sidebar.select_id(id);
            }
        }
    });
    pages.add_named(&home.widget, Some("home"));
    pages.add_named(&synchronization.widget, Some("account"));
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
    let desktop_banner = adw::Banner::builder()
        .title(gettext("Extend DriveSync with desktop extensions."))
        .button_label(gettext("Explore Extensions"))
        .revealed(crate::services::preferences::Preferences::load().show_extensions_banner)
        .build();
    desktop_banner.set_widget_name("dashboard-desktop-integration-banner");
    desktop_banner.connect_button_clicked(|banner| {
        let _ = banner.activate_action("app.desktop-integration", None);
    });
    pages
        .bind_property("visible-child-name", &desktop_banner, "visible")
        .transform_to(|_, name: Option<String>| Some(name.as_deref() == Some("home")))
        .sync_create()
        .build();
    navigation.connect_visible_page_notify({
        let banner = desktop_banner.downgrade();
        move |_| {
            if let Some(banner) = banner.upgrade() {
                banner.set_revealed(
                    crate::services::preferences::Preferences::load().show_extensions_banner,
                );
            }
        }
    });
    content.add_bottom_bar(&desktop_banner);
    history_split.set_content(Some(&content));
    split.set_content(Some(&adw::NavigationPage::new(&history_bin, "DriveSync")));
    let show_account = Rc::new({
        let context = context.clone();
        let synchronization = synchronization.clone();
        let navigation = navigation.downgrade();
        let title = title.downgrade();
        let pages = pages.downgrade();
        move |account: Option<&Account>| {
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
    if let Some(app) = gtk::gio::Application::default() {
        let action = gtk::gio::SimpleAction::new(
            "files-root",
            Some(&<(String, String)>::static_variant_type()),
        );
        let engine = context.engine.clone();
        let show_account = show_account.clone();
        let navigation = navigation.downgrade();
        action.connect_activate(move |_, parameters| {
            let Some((id, action)) = parameters.and_then(|value| value.get::<(String, String)>())
            else {
                return;
            };
            let engine = engine.borrow().clone();
            let show_account = show_account.clone();
            let navigation = navigation.clone();
            gtk::glib::spawn_future_local(async move {
                let Some(engine) = engine else {
                    return;
                };
                let Ok(accounts) = engine
                    .list_accounts(ListAccountsRequest { provider: None })
                    .await
                else {
                    return;
                };
                let Some(account) = accounts
                    .accounts
                    .into_iter()
                    .find(|account| account.id.0 == id)
                else {
                    return;
                };
                show_account(Some(&account));
                if action == "problems" {
                    let status = engine.synchronization_status(account.id.clone()).await.ok();
                    if let (Some(navigation), Some(view)) = (
                        navigation.upgrade(),
                        engine.account_synchronization_view(&account.id),
                    ) {
                        super::pages::diagnostic::show(
                            &navigation,
                            &engine,
                            &account,
                            (&view, status.as_ref()),
                        );
                    }
                }
            });
        });
        app.add_action(&action);
    }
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
                            label.set_label(&crate::core::error_messages::engine_error(&error));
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
    sidebar::exercise(account);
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
mod tests;

#[cfg(test)]
pub(super) fn screenshot_roster(
    navigation: &adw::NavigationView,
    accounts: Vec<Account>,
) -> adw::NavigationPage {
    build_with_accounts(&Context::default(), navigation, accounts)
}
