//! Isolated native lifecycle fixtures; no account or filesystem engine access.
use super::*;
use std::time::Duration;
/// Runs only inside an explicitly selected desktop sandbox, without engine data.
#[test]
#[ignore = "requires an isolated desktop sandbox and background portal permission"]
fn desktop_close_and_reopen() {
    assert_eq!(
        std::env::var("DRIVESYNC_BACKGROUND_TEST").as_deref(),
        Ok("1")
    );
    let app = adw::Application::builder()
        .application_id(crate::application::APP_ID)
        .build();
    let hidden = Rc::new(Cell::new(false));
    let reopened = Rc::new(Cell::new(false));
    let hidden_check = hidden.clone();
    let reopened_check = reopened.clone();
    app.connect_startup(move |app| {
        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("DriveSync background test")
            .build();
        install(app, &window);
        window.present();
        let weak = window.downgrade();
        glib::timeout_add_local_once(Duration::from_millis(300), move || {
            if let Some(window) = weak.upgrade() {
                window.close();
            }
        });
        let app = app.clone();
        let hidden_check = hidden_check.clone();
        let reopened_check = reopened_check.clone();
        glib::timeout_add_local_once(Duration::from_secs(10), move || {
            hidden_check.set(!window.is_visible());
            app.activate_action("show", None);
            reopened_check.set(window.is_visible());
            app.quit();
        });
    });
    app.run_with_args::<&str>(&[]);
    assert!(hidden.get(), "background permission must hide the window");
    assert!(reopened.get(), "show action must restore the hidden window");
}

/// Exercise the actual exported Open method on a private session bus, without OAuth.
#[test]
#[ignore = "requires an isolated GTK display and session bus"]
fn oauth_return_open_presents_existing_setup_and_preserves_file_routing() {
    adw::init().unwrap();
    let app = adw::Application::builder()
        .application_id("com.rtosta.DriveSync.ReturnFixture")
        .build();
    configure_application(&app);
    app.register(None::<&gio::Cancellable>).unwrap();
    let toasts = adw::ToastOverlay::new();
    let main = adw::ApplicationWindow::builder()
        .application(&app)
        .content(&toasts)
        .build();
    main.set_widget_name("drivesync-dashboard");
    let setup = adw::Window::builder()
        .application(&app)
        .transient_for(&main)
        .build();
    setup.set_widget_name("drivesync-account-setup");
    install(&app, &main);
    install_startup(&app, &main, &toasts);
    setup.present();
    let received = Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let capture = received.clone();
    let files = gio::SimpleAction::new(
        "open-managed-files",
        Some(&Vec::<String>::static_variant_type()),
    );
    files.connect_activate(move |_, value| *capture.borrow_mut() = value.unwrap().get().unwrap());
    app.add_action(&files);
    let connection = app.dbus_connection().unwrap();
    let open = |uri: &str| {
        let parameters = (
            vec![uri.to_string()],
            std::collections::HashMap::<String, glib::Variant>::new(),
        )
            .to_variant();
        glib::MainContext::default()
            .block_on(connection.call_future(
                Some("com.rtosta.DriveSync.ReturnFixture"),
                "/com/rtosta/DriveSync/ReturnFixture",
                "org.freedesktop.Application",
                "Open",
                Some(&parameters),
                None,
                gio::DBusCallFlags::NONE,
                5000,
            ))
            .unwrap();
    };
    for uri in ["drivesync://return", "drivesync-devel://return"] {
        open(uri);
        assert!(setup.is_visible());
        assert!(
            !main.is_visible(),
            "return must not present the dashboard behind setup"
        );
        assert!(
            received.borrow().is_empty(),
            "return must not enter the file or OAuth paths"
        );
        assert_eq!(app.windows().len(), 2);
    }
    open("file:///tmp/synthetic.dsgdoc");
    assert_eq!(*received.borrow(), ["file:///tmp/synthetic.dsgdoc"]);
    setup.destroy();
    open("drivesync://return");
    assert!(
        main.is_visible(),
        "a hidden primary must reopen when setup no longer exists"
    );
    assert_eq!(app.windows().len(), 1);
    main.destroy();
}

/// Launched by an isolated session bus service to verify DesktopAppInfo activation.
#[test]
#[ignore = "requires an isolated desktop service launcher and session bus"]
fn oauth_return_service_fixture() {
    assert_eq!(
        std::env::var("DRIVESYNC_RETURN_SERVICE_TEST").as_deref(),
        Ok("1")
    );
    let output = std::path::PathBuf::from(std::env::var("XDG_DATA_HOME").unwrap());
    assert!(output
        .to_string_lossy()
        .starts_with("/tmp/drivesync-return-service-"));
    let app = adw::Application::builder()
        .application_id("com.rtosta.DriveSync.ReturnServiceFixture")
        .build();
    configure_application(&app);
    let completed = Rc::new(Cell::new(false));
    let seen = completed.clone();
    app.connect_startup(move |app| {
        let toasts = adw::ToastOverlay::new();
        let main = adw::ApplicationWindow::builder()
            .application(app)
            .content(&toasts)
            .build();
        let setup = adw::Window::builder()
            .application(app)
            .transient_for(&main)
            .build();
        setup.set_widget_name("drivesync-account-setup");
        install(app, &main);
        install_startup(app, &main, &toasts);
        setup.present();
        let output = output.clone();
        let seen = seen.clone();
        app.connect_activate(move |app| {
            assert!(setup.is_visible() && !main.is_visible());
            assert_eq!(app.windows().len(), 2);
            seen.set(true);
            std::fs::write(output.join("activated"), "existing-setup-presented").unwrap();
            app.quit();
        });
        let app = app.clone();
        glib::timeout_add_local_once(Duration::from_secs(3), move || {
            app.quit();
        });
    });
    app.run_with_args(&["return-service-fixture", "--gapplication-service"]);
    assert!(
        completed.get(),
        "desktop service never received return activation"
    );
}
