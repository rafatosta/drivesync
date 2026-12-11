//! Desktop file activation delegates representation transitions to the public Engine API.
use super::Context;
use adw::{
    gtk::{gio, glib},
    prelude::*,
};
use gettextrs::gettext;

pub(super) fn install(app: &adw::Application, context: &Context) {
    let context = context.clone();
    let action = gio::SimpleAction::new(
        "open-managed-files",
        Some(&Vec::<String>::static_variant_type()),
    );
    let weak_app = app.downgrade();
    action.connect_activate(move |_, parameter| {
        let Some(app) = weak_app.upgrade() else { return; };
        let Some(paths) = parameter.and_then(|value| value.get::<Vec<String>>()).filter(|paths| paths.len() <= 256) else { return; };
        for uri in paths {
            let file = gio::File::for_uri(&uri);
            let context = context.clone();
            let app = app.clone();
            glib::spawn_future_local(async move {
                let _hold = app.hold();
                let result = async {
                    let accounts = super::lifecycle::restore_engine(super::lifecycle::config(), &context).await.map_err(|error| crate::core::error_messages::engine_error(&error))?;
                    let engine = context.engine.borrow().clone().ok_or_else(|| gettext("Synchronization is unavailable. Prepare the account and try again."))?;
                    let mut roots = Vec::new();
                    for account in accounts {
                        if let Ok(Some(config)) = crate::services::configuration::load(&account.id).await {
                            roots.push(config.local_uri);
                        }
                    }
                    let path = crate::services::local_folder::activation_path(&file, &roots).await.map_err(|error| error.to_string())?;
                    if path.extension().is_none_or(|suffix| suffix != "dsync") {
                        let url = engine.native_reference_url(path).await.map_err(|error| crate::core::error_messages::engine_error(&error))?;
                        gtk::UriLauncher::new(&url).launch_future(None::<&gtk::Window>).await.map_err(|error| error.to_string())?;
                        return Ok::<_, String>(());
                    }
                    // No consumer acknowledges a visible per-file progress surface. An installed
                    // extension or an optional hidden column is not that acknowledgement.
                    let notice = gio::Notification::new(&gettext("Downloading file"));
                    notice.set_body(Some(&gettext("DriveSync is downloading the file. It will open when the download finishes.")));
                    app.send_notification(Some("materialization"), &notice);
                    let target = engine.materialize_path(path).await.map_err(|error| crate::core::error_messages::engine_error(&error))?;
                    app.withdraw_notification("materialization");
                    let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(&target)));
                    // The reserved suffix has DriveSync as its default handler. Conventional
                    // content with that original suffix needs a chooser to avoid reactivation.
                    launcher.set_always_ask(target.extension().is_some_and(|suffix| suffix == "dsync"));
                    launcher.launch_future(None::<&gtk::Window>).await.map_err(|error| error.to_string())?;
                    Ok::<_, String>(())
                }.await;
                if let Err(message) = result {
                    let notice = gio::Notification::new(&gettext("The file could not be opened"));
                    notice.set_body(Some(&message));
                    app.send_notification(Some("materialization"), &notice);
                }
            });
        }
    });
    app.add_action(&action);
}
