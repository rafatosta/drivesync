//! Single-instance command routing and session-start feedback. The --background
//! mode never hides an already visible window or starts a second engine.
use super::{portal, publish_status};
use adw::{
    gtk::{gio, glib},
    prelude::*,
};
use std::{cell::Cell, rc::Rc};

/// Enables a registered boolean option so GApplication forwards each invocation
/// to the primary instance rather than inferring startup mode from process globals.
pub(crate) fn configure_application(app: &adw::Application) {
    app.set_flags(
        gio::ApplicationFlags::HANDLES_COMMAND_LINE | gio::ApplicationFlags::HANDLES_OPEN,
    );
    app.add_main_option(
        "background",
        glib::Char::from(0),
        glib::OptionFlags::NONE,
        glib::OptionArg::None,
        "Start without presenting a window",
        None,
    );
}

/// Requests native startup registration once per primary process. A permission
/// failure opens the window and exposes its limitation without blocking manual use.
pub(crate) fn install_startup(
    app: &adw::Application,
    window: &adw::ApplicationWindow,
    toasts: &adw::ToastOverlay,
) {
    // GtkApplication applies the desktop activation token before emitting Open.
    // Keep presentation synchronous so that token reaches the selected window.
    app.connect_open(|app, files, _| {
        let uris: Vec<_> = files.iter().map(|file| file.uri().to_string()).collect();
        dispatch_open(app, &uris);
    });
    let first = Cell::new(true);
    let weak_window = window.downgrade();
    let weak_toasts = toasts.downgrade();
    let request_startup = Rc::new(move || {
        if !first.replace(false) {
            return;
        }
        let weak_window = weak_window.clone();
        let weak_toasts = weak_toasts.clone();
        glib::spawn_future_local(async move {
            let grant = portal::request().await;
            if let (Some(window), Some(toasts)) = (weak_window.upgrade(), weak_toasts.upgrade()) {
                apply_grant(&window, &toasts, grant);
            }
        });
    });
    let on_activate = request_startup.clone();
    app.connect_activate(move |_| on_activate());
    app.connect_command_line(move |app, command| {
        // A desktop URI launch is forwarded to this primary instance just like
        // a manual launch. URI contents never participate in authentication.
        let hidden = command.options_dict().contains("background");
        let uris: Vec<String> = command
            .arguments()
            .into_iter()
            .skip(1)
            .filter(|arg| arg.to_str().is_some_and(|text| !text.starts_with('-')))
            .map(|arg| command.create_file_for_arg(&arg).uri().to_string())
            .collect();
        let has_files = uris.iter().any(|uri| !is_return_scheme(uri));
        if !uris.is_empty() {
            dispatch_open(app, &uris);
        } else if !hidden {
            app.activate();
        }
        if !has_files {
            request_startup();
        }
        glib::ExitCode::SUCCESS
    });
}

fn is_return_scheme(uri: &str) -> bool {
    uri.starts_with("drivesync:") || uri.starts_with("drivesync-devel:")
}
fn dispatch_open(app: &adw::Application, uris: &[String]) {
    let files: Vec<_> = uris
        .iter()
        .filter(|uri| !is_return_scheme(uri))
        .cloned()
        .collect();
    if !files.is_empty() && app.lookup_action("open-managed-files").is_some() {
        app.activate_action("open-managed-files", Some(&files.to_variant()));
    }
    if files.is_empty()
        || uris.iter().any(|uri| {
            matches!(
                uri.as_str(),
                "drivesync://return" | "drivesync-devel://return"
            )
        })
    {
        app.activate();
    }
}

/// Startup success leaves visibility untouched: normal launches already opened
/// the window, while session launches remain hidden. Late grants cannot hide a
/// window that was reopened while the portal was answering.
fn apply_grant(window: &adw::ApplicationWindow, toasts: &adw::ToastOverlay, grant: portal::Grant) {
    if !grant.background || !grant.autostart {
        let target = window
            .application()
            .and_downcast::<adw::Application>()
            .map(|app| super::presentation_window(&app, window.upcast_ref()))
            .unwrap_or_else(|| window.clone().upcast());
        target.present();
        let message = if !grant.background {
            "Background execution was not allowed. Keep DriveSync open to manage accounts."
        } else {
            "Automatic startup could not be enabled. Open DriveSync manually to manage accounts."
        };
        toasts.add_toast(adw::Toast::new(message));
    } else {
        publish_status();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::background::install;
    use std::{cell::RefCell, time::Duration};
    /// Both denial paths must expose the window; successful late replies must
    /// never hide a window the user has already reopened.
    #[test]
    #[ignore = "requires a desktop display"]
    fn denied_startup_and_late_success_preserve_manual_use() {
        adw::init().unwrap();
        let app = adw::Application::builder()
            .application_id("com.rtosta.DriveSync.StartupFixture")
            .flags(gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(None::<&gio::Cancellable>).unwrap();
        let toasts = adw::ToastOverlay::new();
        let window = adw::ApplicationWindow::builder()
            .application(&app)
            .content(&toasts)
            .build();
        apply_grant(&window, &toasts, portal::Grant::default());
        assert!(window.is_visible());
        window.set_visible(false);
        apply_grant(
            &window,
            &toasts,
            portal::Grant {
                background: true,
                autostart: false,
            },
        );
        assert!(window.is_visible());
        apply_grant(
            &window,
            &toasts,
            portal::Grant {
                background: true,
                autostart: true,
            },
        );
        assert!(window.is_visible());
        window.destroy();
    }

    /// The real portal registers the login command, while the test only creates
    /// a native window. It never initializes the engine or reads credentials.
    #[test]
    #[ignore = "requires a desktop sandbox and explicit autostart opt-in"]
    fn session_launch_stays_hidden_and_launcher_activation_reopens() {
        assert_eq!(
            std::env::var("DRIVESYNC_BACKGROUND_TEST").as_deref(),
            Ok("1")
        );
        let app = adw::Application::builder()
            .application_id(crate::application::APP_ID)
            .build();
        configure_application(&app);
        let observed = Rc::new(RefCell::new(None));
        let capture = observed.clone();
        app.connect_startup(move |app| {
            let toasts = adw::ToastOverlay::new();
            let window = adw::ApplicationWindow::builder()
                .application(app)
                .content(&toasts)
                .build();
            install(app, &window);
            install_startup(app, &window, &toasts);
            let capture = capture.clone();
            let app = app.clone();
            glib::timeout_add_local_once(Duration::from_secs(3), move || {
                let hidden = !window.is_visible();
                app.activate();
                let visible = window.is_visible();
                *capture.borrow_mut() = Some((hidden, visible));
                app.quit();
            });
        });
        app.run_with_args(&["drivesync-startup-fixture", "--background"]);
        assert_eq!(*observed.borrow(), Some((true, true)));
    }
}
