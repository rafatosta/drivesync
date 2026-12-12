//! In-window preferences navigation built with libadwaita components.
use super::{ColorScheme, Preferences};
use adw::{gtk, prelude::*};
use gettextrs::gettext;
use std::{cell::Cell, rc::Rc};

/// Applies the stored color scheme and registers `app.preferences` (Ctrl+,).
pub(crate) fn install(
    app: &adw::Application,
    navigation: &adw::NavigationView,
    toasts: &adw::ToastOverlay,
    context: &crate::application::Context,
) {
    adw::StyleManager::default()
        .set_color_scheme(super::appearance(Preferences::load().color_scheme));
    for (name, section) in [
        ("preferences", "accounts"),
        ("desktop-integration", "desktop"),
    ] {
        let action = gtk::gio::SimpleAction::new(name, None);
        let weak_navigation = navigation.downgrade();
        let weak_toasts = toasts.downgrade();
        let context = context.clone();
        action.connect_activate(move |_, _| {
            let (Some(nav), Some(toasts)) = (weak_navigation.upgrade(), weak_toasts.upgrade())
            else {
                return;
            };
            if nav.root().is_none() || !nav.is_sensitive() {
                return;
            }
            if let Some(page) = nav.visible_page() {
                if page.widget_name() == "drivesync-preferences" {
                    return;
                }
            }
            nav.push(&build_with_context(&context, &nav, &toasts, None, section));
        });
        app.add_action(&action);
    }
    app.set_accels_for_action("app.preferences", &["<Primary>comma"]);
}

/// Builds the preferences submenu and its content inside the main navigation.
#[cfg(test)]
pub(crate) fn build(
    navigation: &adw::NavigationView,
    toasts: &adw::ToastOverlay,
) -> adw::NavigationPage {
    build_with_context(
        &crate::application::Context::default(),
        navigation,
        toasts,
        None,
        "accounts",
    )
}
fn build_with_context(
    context: &crate::application::Context,
    navigation: &adw::NavigationView,
    toasts: &adw::ToastOverlay,
    selected_account: Option<drivesync_engine::AccountId>,
    selected_section: &str,
) -> adw::NavigationPage {
    let split = adw::NavigationSplitView::builder()
        .min_sidebar_width(220.0)
        .max_sidebar_width(280.0)
        .sidebar_width_fraction(0.3)
        .build();
    split.set_widget_name("preferences-split");
    let sidebar = adw::ToolbarView::new();
    let sidebar_header = adw::HeaderBar::new();
    sidebar_header.set_show_back_button(false);
    let back = gtk::Button::from_icon_name("go-previous-symbolic");
    back.set_widget_name("preferences-back");
    back.set_tooltip_text(Some(&gettextrs::gettext("Back")));
    let weak_navigation = navigation.downgrade();
    back.connect_clicked(move |_| {
        if let Some(nav) = weak_navigation.upgrade() {
            nav.pop();
        }
    });
    sidebar_header.pack_start(&back);
    sidebar.add_top_bar(&sidebar_header);
    let sidebar_content = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let search = gtk::SearchEntry::builder()
        .placeholder_text(gettext("Search Preferences"))
        .margin_top(12)
        .margin_start(12)
        .margin_end(12)
        .build();
    search.set_widget_name("preferences-search");
    sidebar_content.append(&search);
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .activate_on_single_click(true)
        .css_classes(["navigation-sidebar"])
        .build();
    list.set_widget_name("preferences-list");
    sidebar_content.append(&list);
    let no_results = gtk::Label::builder()
        .label(gettext("No matching preferences"))
        .css_classes(["dim-label"])
        .margin_top(12)
        .visible(false)
        .build();
    sidebar_content.append(&no_results);
    let sidebar_scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&sidebar_content)
        .build();
    sidebar.set_content(Some(&sidebar_scroll));
    split.set_sidebar(Some(&adw::NavigationPage::new(
        &sidebar,
        &gettextrs::gettext("Preferences"),
    )));

    let toolbar = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    split
        .bind_property("collapsed", &header, "show-back-button")
        .sync_create()
        .build();
    toolbar.add_top_bar(&header);
    let pages = gtk::Stack::new();
    pages.set_widget_name("preferences-pages");
    toolbar.set_content(Some(&pages));
    let content = adw::NavigationPage::new(&toolbar, &gettext("Appearance"));
    split.set_content(Some(&content));

    let appearance_page = adw::PreferencesPage::new();
    let appearance = adw::PreferencesGroup::builder()
        .title(gettext("Appearance"))
        .build();
    let labels = ColorScheme::ALL.map(|scheme| gettext(scheme.label()));
    let schemes = gtk::StringList::new(&labels.each_ref().map(String::as_str));
    let theme = adw::ComboRow::builder()
        .title(gettext("Color Scheme"))
        .subtitle(gettext("Choose between the system setting, light or dark"))
        .model(&schemes)
        .build();
    theme.set_widget_name("preferences-theme");
    let current = Preferences::load();
    theme.set_selected(
        ColorScheme::ALL
            .iter()
            .position(|scheme| *scheme == current.color_scheme)
            .unwrap_or(0) as u32,
    );
    appearance.add(&theme);
    appearance_page.add(&appearance);
    pages.add_named(&appearance_page, Some("appearance"));

    let background_page = adw::PreferencesPage::new();
    let background = adw::PreferencesGroup::builder()
        .title(gettext("Background"))
        .description(gettext("DriveSync can continue running after the window is closed when background execution is allowed."))
        .build();
    let keep = adw::SwitchRow::builder()
        .title(gettext("Continue in Background When Closed"))
        .subtitle(gettext(
            "Keep DriveSync running after the window is closed; otherwise closing quits",
        ))
        .active(current.keep_running)
        .build();
    keep.set_widget_name("preferences-keep-running");
    background.add(&keep);
    let notify = adw::SwitchRow::builder()
        .title(gettext("Notify When Running in Background"))
        .subtitle(gettext("Show a notification when the window is closed"))
        .active(current.notify_on_close)
        .sensitive(current.keep_running)
        .build();
    notify.set_widget_name("preferences-notify");
    background.add(&notify);
    background_page.add(&background);

    pages.add_named(&background_page, Some("background"));

    let desktop_page = adw::PreferencesPage::new();
    let desktop = adw::PreferencesGroup::builder()
        .title(gettext("Desktop Integration"))
        .description(gettext("Follow synchronization in GNOME Shell and Nautilus. DriveSync works independently of these optional extensions."))
        .build();
    let share = adw::SwitchRow::builder()
        .title(gettext("Share Synchronization Details"))
        .subtitle(gettext(
            "Share account display names, file names and local folder paths with applications in this session. Required for Nautilus; GNOME Shell can show basic status without it.",
        ))
        .active(current.share_synchronization_details)
        .build();
    share.set_widget_name("preferences-share-sync-details");
    desktop.add(&share);
    desktop_page.add(&desktop);
    let extensions = adw::PreferencesGroup::builder()
        .title(gettext("Extensions"))
        .description(gettext("Install extensions separately, then activate GNOME Shell or restart Nautilus. Status is available while DriveSync is running."))
        .build();
    for (title, subtitle, icon, uri) in [
        (
            "GNOME Shell",
            "Follow synchronization from the top bar.",
            "preferences-desktop-display-symbolic",
            "https://github.com/drivesync-org/gnome-shell",
        ),
        (
            "Nautilus",
            "View synchronization status directly on files and folders.",
            "folder-symbolic",
            "https://github.com/drivesync-org/nautilus",
        ),
    ] {
        let row = adw::ActionRow::builder()
            .title(title)
            .subtitle(gettext(subtitle))
            .activatable(true)
            .build();
        row.add_prefix(&gtk::Image::from_icon_name(icon));
        row.add_suffix(&gtk::Image::from_icon_name("adw-external-link-symbolic"));
        row.connect_activated(move |row| {
            let parent = row.root().and_downcast::<gtk::Window>();
            gtk::UriLauncher::new(uri).launch(parent.as_ref(), gtk::gio::Cancellable::NONE, |_| {});
        });
        extensions.add(&row);
    }
    desktop_page.add(&extensions);
    let home = adw::PreferencesGroup::builder()
        .title(gettext("Home"))
        .build();
    let show_banner = adw::SwitchRow::builder()
        .title(gettext("Show Extensions Suggestion"))
        .subtitle(gettext(
            "Show a banner about desktop extensions on the home page.",
        ))
        .active(current.show_extensions_banner)
        .build();
    show_banner.set_widget_name("preferences-show-extensions-banner");
    home.add(&show_banner);
    desktop_page.add(&home);
    pages.add_named(&desktop_page, Some("desktop"));

    pages.add_named(
        &super::configuration::build(context, navigation, toasts, selected_account),
        Some("accounts"),
    );
    let sections = [
        ("accounts", "Accounts", "avatar-default-symbolic", "accounts nickname name local remote folder configuration"),
        ("appearance", "Appearance", "preferences-desktop-appearance-symbolic", "color scheme choose between the system setting follow system light or dark"),
        ("background", "Background", "application-x-executable-symbolic", "drivesync continues running after the window is closed notify when running in background show a notification when the window is closed"),
        ("desktop", "Desktop Integration", "application-x-addon-symbolic", "share synchronization details extensions gnome shell nautilus files folders accounts privacy"),
    ];
    for (_, title, icon, _) in sections {
        let row = adw::ActionRow::builder()
            .title(gettextrs::gettext(title))
            .build();
        row.add_prefix(&gtk::Image::from_icon_name(icon));
        list.append(&row);
    }
    let weak_pages = pages.downgrade();
    let weak_content = content.downgrade();
    let weak_split = split.downgrade();
    list.connect_row_selected(move |_, row| {
        if let (Some(row), Some(pages), Some(content)) =
            (row, weak_pages.upgrade(), weak_content.upgrade())
        {
            if let Some((name, title, _, _)) = sections.get(row.index() as usize) {
                pages.set_visible_child_name(name);
                content.set_title(&gettextrs::gettext(*title));
            }
        }
    });
    list.select_row(
        sections
            .iter()
            .position(|(name, _, _, _)| *name == selected_section)
            .and_then(|index| list.row_at_index(index as i32))
            .as_ref(),
    );
    if selected_section == "desktop" {
        split.set_show_content(true);
    }
    list.connect_row_activated(move |_, _| {
        if let Some(split) = weak_split.upgrade() {
            split.set_show_content(true);
        }
    });
    let weak_list = list.downgrade();
    let weak_no_results = no_results.downgrade();
    search.connect_search_changed(move |entry| {
        if let (Some(list), Some(no_results)) = (weak_list.upgrade(), weak_no_results.upgrade()) {
            let query = entry.text().to_lowercase();
            let query = query.trim();
            let mut first_match = None;
            for (index, (_, title, _, terms)) in sections.iter().enumerate() {
                let title = gettext(*title).to_lowercase();
                let matches = query
                    .split_whitespace()
                    .all(|word| title.contains(word) || terms.contains(word));
                if let Some(row) = list.row_at_index(index as i32) {
                    row.set_visible(matches);
                    if matches && first_match.is_none() {
                        first_match = Some(row);
                    }
                }
            }
            no_results.set_visible(first_match.is_none());
            if list
                .selected_row()
                .is_none_or(|row| !row.property::<bool>("visible"))
            {
                list.select_row(first_match.as_ref());
            }
        }
    });
    let breakpoint = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
        adw::BreakpointConditionLengthType::MaxWidth,
        660.0,
        adw::LengthUnit::Sp,
    ));
    breakpoint.add_setter(&split, "collapsed", Some(&true.to_value()));
    let bin = adw::BreakpointBin::new();
    bin.set_width_request(320);
    bin.set_height_request(320);
    bin.set_child(Some(&split));
    bin.add_breakpoint(breakpoint);
    let page = adw::NavigationPage::new(&bin, &gettextrs::gettext("Preferences"));
    page.set_widget_name("drivesync-preferences");

    // Handlers re-read the file so each control changes only its own setting.
    let weak_toasts = toasts.downgrade();
    let report = Rc::new(move |result: Result<(), gtk::glib::Error>| {
        if let (Err(_), Some(toasts)) = (result, weak_toasts.upgrade()) {
            toasts.add_toast(adw::Toast::new(&gettext("Preferences could not be saved")));
        }
    });
    let save_theme = report.clone();
    let save_keep = report.clone();
    let save_notify = report.clone();
    let save_share = report.clone();
    let banner_updating = Cell::new(false);
    show_banner.connect_active_notify(move |row| {
        if banner_updating.get() {
            return;
        }
        let mut value = Preferences::load();
        let previous = value.show_extensions_banner;
        value.show_extensions_banner = row.is_active();
        let result = value.save();
        if result.is_err() {
            banner_updating.set(true);
            row.set_active(previous);
            banner_updating.set(false);
        }
        report(result);
    });
    theme.connect_selected_notify(move |row| {
        let scheme = ColorScheme::ALL
            .get(row.selected() as usize)
            .copied()
            .unwrap_or_default();
        adw::StyleManager::default().set_color_scheme(super::appearance(scheme));
        let mut value = Preferences::load();
        value.color_scheme = scheme;
        save_theme(value.save());
    });
    let dependent = notify.downgrade();
    keep.connect_active_notify(move |row| {
        if let Some(notify) = dependent.upgrade() {
            notify.set_sensitive(row.is_active());
        }
        let mut value = Preferences::load();
        value.keep_running = row.is_active();
        save_keep(value.save());
    });
    notify.connect_active_notify(move |row| {
        let mut value = Preferences::load();
        value.notify_on_close = row.is_active();
        save_notify(value.save());
    });
    let share_context = context.clone();
    let updating = Rc::new(Cell::new(false));
    share.connect_active_notify(move |row| {
        if updating.get() {
            return;
        }
        if row.is_active() {
            updating.set(true);
            row.set_active(false);
            updating.set(false);
            let dialog = adw::AlertDialog::builder()
                .heading(gettext("Share synchronization details?"))
                .body(gettext("Other applications in your session will be able to access file names, account display names and synchronized folder paths.\n\nTurning this option off prevents further sharing of these details, but does not remove information received previously."))
                .build();
            dialog.add_responses(&[("cancel", &gettext("Cancel")), ("allow", &gettext("Allow"))]);
            dialog.set_response_appearance("allow", adw::ResponseAppearance::Suggested);
            dialog.set_default_response(Some("cancel"));
            dialog.set_close_response("cancel");
            dialog.set_widget_name("share-sync-details-confirmation");
            let weak_row = row.downgrade();
            let updating = updating.clone();
            let context = share_context.clone();
            let report = save_share.clone();
            dialog.connect_response(None, move |_, response| {
                if response != "allow" {
                    return;
                }
                let Some(row) = weak_row.upgrade() else { return };
                let mut value = Preferences::load();
                value.share_synchronization_details = true;
                let result = value.save();
                if result.is_ok() {
                    updating.set(true);
                    row.set_active(true);
                    updating.set(false);
                    crate::services::desktop_integration::set_share_details(&context.desktop, true);
                }
                report(result);
            });
            dialog.present(Some(row));
        } else {
            let mut value = Preferences::load();
            value.share_synchronization_details = false;
            let result = value.save();
            if result.is_err() {
                updating.set(true);
                row.set_active(true);
                updating.set(false);
            } else {
                crate::services::desktop_integration::set_share_details(&share_context.desktop, false);
            }
            save_share(result);
        }
    });
    page
}

/// Opens the account list and then the requested account, preserving Back navigation.
pub(crate) fn show_account(
    context: &crate::application::Context,
    navigation: &adw::NavigationView,
    toasts: &adw::ToastOverlay,
    account: drivesync_engine::AccountId,
) {
    if navigation.root().is_none() || !navigation.is_sensitive() {
        return;
    }
    navigation.push(&build_with_context(
        context,
        navigation,
        toasts,
        Some(account),
        "accounts",
    ));
}
