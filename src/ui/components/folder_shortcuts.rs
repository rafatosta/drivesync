//! Account-bound cards that open the saved local and remote folders.
use crate::services::configuration::Configuration;
use adw::{gtk, prelude::*};
use drivesync_engine::{Account, ProviderId};
use gettextrs::gettext;
use gtk::{gio, glib};
use std::cell::Cell;
use std::rc::Rc;

/// Two shortcuts are rebuilt whenever the selected account changes.
#[derive(Clone)]
pub(crate) struct FolderShortcuts {
    pub(crate) widget: gtk::Box,
    cards: gtk::Box,
    feedback: gtk::Label,
    generation: Rc<Cell<u64>>,
}

impl FolderShortcuts {
    pub(crate) fn new() -> Self {
        let widget = gtk::Box::new(gtk::Orientation::Vertical, 6);
        widget.set_widget_name("folder-shortcuts");
        widget.set_visible(false);
        let cards = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .homogeneous(true)
            .build();
        cards.set_widget_name("folder-shortcut-cards");
        let feedback = gtk::Label::builder()
            .wrap(true)
            .xalign(0.0)
            .css_classes(["dim-label", "caption"])
            .visible(false)
            .build();
        feedback.set_widget_name("folder-shortcuts-feedback");
        widget.append(&cards);
        widget.append(&feedback);
        Self {
            widget,
            cards,
            feedback,
            generation: Rc::default(),
        }
    }

    /// Clears previous cards before loading the selected account's configuration.
    pub(crate) fn set_account(&self, account: Option<&Account>) {
        let generation = self.generation.get().wrapping_add(1);
        self.generation.set(generation);
        while let Some(child) = self.cards.first_child() {
            self.cards.remove(&child);
        }
        self.feedback.set_label("");
        self.feedback.set_visible(false);
        let Some(account) = account else {
            self.widget.set_visible(false);
            return;
        };
        let id = account.id.clone();
        let provider = account.provider.clone();
        let generations = self.generation.clone();
        let cards = self.cards.downgrade();
        let feedback = self.feedback.downgrade();
        let widget = self.widget.downgrade();
        glib::spawn_future_local(async move {
            let result = crate::services::configuration::load(&id).await;
            if generations.get() != generation {
                return;
            }
            let (Some(cards), Some(feedback), Some(widget)) =
                (cards.upgrade(), feedback.upgrade(), widget.upgrade())
            else {
                return;
            };
            match result {
                Ok(Some(configuration)) => {
                    render(&cards, &feedback, &configuration, &provider);
                    widget.set_visible(true);
                }
                Ok(None) => widget.set_visible(false),
                Err(_) => {
                    feedback.set_label(&gettext(
                        "Saved configuration could not be read. Your account has been preserved.",
                    ));
                    feedback.set_visible(true);
                    widget.set_visible(true);
                }
            }
        });
    }
}

fn render(
    cards: &gtk::Box,
    feedback: &gtk::Label,
    configuration: &Configuration,
    provider: &ProviderId,
) {
    let remote = card(
        "folder-remote-symbolic",
        "adw-external-link-symbolic",
        &gettext("Folder in Drive"),
        &configuration.remote_path,
    );
    remote.set_widget_name("folder-shortcut-remote");
    remote.set_sensitive(provider.0 == "google");
    let id = configuration.remote_id.clone();
    let feedback = feedback.downgrade();
    let remote_feedback = feedback.clone();
    remote.connect_clicked(move |button| {
        launch(button, Target::Remote(id.clone()), remote_feedback.clone());
    });
    cards.append(&remote);

    let local = card(
        "folder-symbolic",
        "folder-open-symbolic",
        &gettext("Folder on this computer"),
        &local_path(&configuration.local_display_path),
    );
    local.set_widget_name("folder-shortcut-local");
    let uri = configuration.local_uri.clone();
    local.connect_clicked(move |button| {
        launch(button, Target::Local(uri.clone()), feedback.clone());
    });
    cards.append(&local);
}

fn card(icon: &str, suffix: &str, title: &str, subtitle: &str) -> gtk::Button {
    let layout = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    layout.set_margin_top(12);
    layout.set_margin_bottom(12);
    layout.set_margin_start(16);
    layout.set_margin_end(16);
    let leading = gtk::Image::from_icon_name(icon);
    leading.set_pixel_size(32);
    leading.set_valign(gtk::Align::Center);
    leading.add_css_class("accent");
    layout.append(&leading);
    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    text.set_hexpand(true);
    text.set_valign(gtk::Align::Center);
    let title_label = gtk::Label::builder()
        .label(title)
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["heading"])
        .build();
    let subtitle_label = gtk::Label::builder()
        .label(subtitle)
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::Middle)
        .css_classes(["dim-label"])
        .build();
    text.append(&title_label);
    text.append(&subtitle_label);
    layout.append(&text);
    let trailing = gtk::Image::from_icon_name(suffix);
    trailing.set_valign(gtk::Align::Center);
    trailing.add_css_class("dim-label");
    layout.append(&trailing);
    let button = gtk::Button::builder()
        .hexpand(true)
        .halign(gtk::Align::Fill)
        .child(&layout)
        .css_classes(["card"])
        .build();
    button.set_tooltip_text(Some(subtitle));
    button.update_property(&[gtk::accessible::Property::Label(&format!(
        "{title}: {subtitle}"
    ))]);
    button
}

enum Target {
    Local(String),
    Remote(String),
}

fn launch(button: &gtk::Button, target: Target, feedback: glib::WeakRef<gtk::Label>) {
    let Some(parent) = button.root().and_downcast::<gtk::Window>() else {
        return;
    };
    button.set_sensitive(false);
    let button = button.downgrade();
    glib::spawn_future_local(async move {
        let result = match target {
            Target::Local(uri) => {
                gtk::FileLauncher::new(Some(&gio::File::for_uri(&uri)))
                    .launch_future(Some(&parent))
                    .await
            }
            Target::Remote(id) => {
                gtk::UriLauncher::new(&remote_url(&id))
                    .launch_future(Some(&parent))
                    .await
            }
        };
        if let Some(button) = button.upgrade() {
            button.set_sensitive(true);
        }
        let Some(feedback) = feedback.upgrade() else {
            return;
        };
        match result {
            Ok(()) => {
                feedback.set_label("");
                feedback.set_visible(false);
            }
            Err(error) => {
                feedback.set_label(&error.to_string());
                feedback.set_visible(true);
            }
        }
    });
}

fn remote_url(id: &str) -> String {
    let id = glib::uri_escape_string(id, None::<&str>, false);
    format!("https://drive.google.com/drive/folders/{id}")
}

/// Shortens paths inside the home directory for compact presentation.
fn local_path(path: &str) -> String {
    let home = glib::home_dir();
    let Ok(rest) = std::path::Path::new(&path).strip_prefix(&home) else {
        return path.to_owned();
    };
    if rest.as_os_str().is_empty() {
        "~".into()
    } else {
        format!("~/{}", rest.display())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::setup;

    #[test]
    fn home_paths_are_abbreviated_without_changing_other_locations() {
        let home = glib::home_dir();
        let uri = gio::File::for_path(home.join("DriveSync/Pessoal"))
            .uri()
            .to_string();
        assert_eq!(
            local_path(&setup::display_path(&uri)),
            "~/DriveSync/Pessoal"
        );
        let outside = gio::File::for_path("/tmp/drivesync-shortcut")
            .uri()
            .to_string();
        assert_eq!(
            local_path(&setup::display_path(&outside)),
            "/tmp/drivesync-shortcut"
        );
    }

    #[test]
    fn remote_url_keeps_the_drive_folder_identity() {
        assert_eq!(
            remote_url("folder-id"),
            "https://drive.google.com/drive/folders/folder-id"
        );
    }
}
