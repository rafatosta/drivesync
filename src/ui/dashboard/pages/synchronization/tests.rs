use super::*;
/// Reads a copied account roster without restoring bindings or starting a worker.
#[test]
#[ignore = "Requires an isolated GTK display and a copy of the authorized test account"]
fn public_dashboard_account_selection() {
    adw::init().unwrap();
    let directory = std::path::PathBuf::from(std::env::var("DRIVESYNC_ISOLATED_ROSTER").unwrap());
    assert!(directory.starts_with("/tmp/"));
    gtk::glib::MainContext::default().block_on(async {
        let engine = drivesync_engine::Engine::open(drivesync_engine::EngineConfig {
            data_directory: directory,
            application_id: "com.rtosta.DriveSync.Devel".into(),
            google_oauth_file: Some(
                std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("data/oauth/development.json"),
            ),
        })
        .await
        .unwrap();
        let accounts = engine
            .list_accounts(drivesync_engine::ListAccountsRequest { provider: None })
            .await
            .unwrap()
            .accounts;
        let account = accounts
            .iter()
            .find(|a| a.email.as_deref() == Some("rtosta.coc@gmail.com"))
            .unwrap();
        let context = Context::default();
        context.engine.replace(Some(engine.clone()));
        let navigation = adw::NavigationView::new();
        let page = SynchronizationView::new();
        let global = global(&context);
        let global_weak = global.downgrade();
        let original = page.widget.first_child().unwrap();
        let start = std::time::Instant::now();
        for _ in 0..32 {
            page.select(&context, &navigation, Some(account));
            assert!(page.widget.is_visible());
            assert_eq!(page.widget.first_child().unwrap(), original);
            page.select(&context, &navigation, None);
            assert!(!page.widget.is_visible());
        }
        eprintln!("32 select/deselect cycles: {:?}", start.elapsed());
        page.select(&context, &navigation, Some(account));
        let result = engine.remote_folder_root(account.id.clone()).await;
        eprintln!(
            "Read-only Google root query: {:?}",
            result.map(|_| ()).map_err(|e| e.kind)
        );
        assert_eq!(engine.synchronization_view().active_accounts, 0);
        drop(global);
        assert!(global_weak.upgrade().is_none());
        let weak = page.widget.downgrade();
        drop(page);
        assert!(weak.upgrade().is_none());
    });
}

#[test]
#[ignore = "Requires an isolated GTK display"]
fn public_dashboard_two_profiles() {
    use drivesync_engine::{AccountId, AccountState, ProviderId, Timestamp};
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    crate::core::i18n::init();
    adw::init().unwrap();
    if let Ok(dir) = std::env::var("DRIVESYNC_PREVIEW_LOCALEDIR") {
        gettextrs::bindtextdomain("drivesync", dir).unwrap();
    }
    let directory = std::env::temp_dir().join(format!(
        "drivesync-public-{}",
        gtk::glib::uuid_string_random()
    ));
    std::fs::create_dir(&directory).unwrap();
    std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut records = serde_json::Map::new();
    let accounts = [AccountState::Connected, AccountState::Unavailable].map(|state| {
        let id = if state == AccountState::Connected {
            "connected"
        } else {
            "offline"
        };
        let a = Account {
            id: AccountId(id.into()),
            provider: ProviderId("google".into()),
            provider_user_id: id.into(),
            display_name: Some(
                "Perfil de teste com nome extenso para a navegação compartilhada".into(),
            ),
            email: None,
            state,
            created_at: Timestamp { unix_millis: 0 },
            updated_at: Timestamp { unix_millis: 0 },
        };
        records.insert(
            id.into(),
            serde_json::json!({"account":a,"key":format!("google:{id}:fixture")}),
        );
        a
    });
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(directory.join("accounts.json"))
        .unwrap();
    serde_json::to_writer(file,&serde_json::json!({"version":1,"application":"com.rtosta.DriveSync.Fixture","records":records,"intent":null})).unwrap();
    gtk::glib::MainContext::default().block_on(async {
        let engine = drivesync_engine::Engine::open(drivesync_engine::EngineConfig {
            data_directory: directory,
            application_id: "com.rtosta.DriveSync.Fixture".into(),
            google_oauth_file: None,
        })
        .await
        .unwrap();
        let context = Context::default();
        context.engine.replace(Some(engine.clone()));
        let navigation = adw::NavigationView::new();
        let page = SynchronizationView::new();
        for _ in 0..32 {
            for account in &accounts {
                page.select(&context, &navigation, Some(account));
                assert!(page.widget.is_visible());
                let expected = engine.account_synchronization_view(&account.id).unwrap();
                assert_eq!(
                    page.card.summary_text(),
                    gettextrs::gettext(if expected.state.available {
                        "Synchronization not started"
                    } else {
                        "Synchronization unavailable"
                    })
                );
            }
        }
        gtk::glib::timeout_future(std::time::Duration::from_millis(30)).await;
        assert_eq!(
            page.card.summary_text(),
            gettextrs::gettext("Synchronization unavailable")
        );
        assert_eq!(engine.synchronization_view().accounts.len(), 2);
        let dashboard = super::super::overview::build(&context, &navigation);
        navigation.add(&dashboard);
        let window = gtk::Window::builder()
            .child(&navigation)
            .default_width(960)
            .default_height(640)
            .build();
        window.present();
        gtk::glib::timeout_future(std::time::Duration::from_millis(450)).await;
        if let Ok(dir) = std::env::var("DRIVESYNC_GUI_CAPTURES") {
            let snapshot = gtk::Snapshot::new();
            gtk::WidgetPaintable::new(Some(&window)).snapshot(
                &snapshot,
                window.width() as f64,
                window.height() as f64,
            );
            let node = snapshot.to_node().unwrap_or_else(|| {
                let child = window.child().unwrap();
                child.allocate(window.width(), window.height(), -1, None);
                let snapshot = gtk::Snapshot::new();
                window.snapshot_child(&child, &snapshot);
                snapshot.to_node().unwrap()
            });
            window
                .renderer()
                .unwrap()
                .render_texture(node, None)
                .save_to_png(format!("{dir}/dashboard.png"))
                .unwrap();
        }
        page.card.details.emit_clicked();
        for _ in 0..50 {
            if navigation
                .visible_page()
                .is_some_and(|p| p.widget_name() == "synchronization-diagnostic")
            {
                break;
            }
            gtk::glib::timeout_future(std::time::Duration::from_millis(10)).await;
        }
        assert_eq!(
            navigation.visible_page().unwrap().widget_name(),
            "synchronization-diagnostic"
        );
        assert!(navigation.pop());
        window.close();
    });
}
