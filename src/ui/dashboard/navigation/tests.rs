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
    serde_json::to_writer(file, &serde_json::json!({"version": 0, "application": "com.rtosta.DriveSync.Fixture", "records": records, "intent": null})).unwrap();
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
        window.present();
        let accounts = find(page.upcast_ref(), "dashboard-accounts")
            .unwrap()
            .downcast::<gtk::ListBox>()
            .unwrap();
        let banner = find(page.upcast_ref(), "dashboard-desktop-integration-banner").unwrap();
        assert!(banner.is_visible());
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
        health_list.emit_by_name::<()>("row-activated", &[&health_list.row_at_index(0).unwrap()]);
        assert_eq!(accounts.selected_row().unwrap().index(), 0);
        assert!(home.selected_row().is_none());
        assert_eq!(title.title(), "Fixture");
        assert_eq!(stack.visible_child_name().as_deref(), Some("account"));
        assert!(!banner.is_visible());
        home.select_row(home.row_at_index(0).as_ref());
        assert!(banner.is_visible());
        health_list.emit_by_name::<()>("row-activated", &[&health_list.row_at_index(1).unwrap()]);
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
