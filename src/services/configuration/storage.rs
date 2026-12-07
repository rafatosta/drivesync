//! Existing versioned GKeyFile format and atomic configuration storage.
use super::Configuration;
use adw::gtk::{gio, glib};
use drivesync_engine::AccountId;
use gio::prelude::*;
pub(super) fn invalid() -> glib::Error {
    glib::Error::new(
        gio::IOErrorEnum::InvalidData,
        "Invalid completed setup configuration",
    )
}
impl Configuration {
    pub(super) fn encode(&self) -> String {
        let key = glib::KeyFile::new();
        key.set_integer("Configuration", "version", 2);
        key.set_boolean("Configuration", "on-demand", self.on_demand);
        key.set_string("Configuration", "account-id", &self.account_id.0);
        key.set_string("Configuration", "local-uri", &self.local_uri);
        key.set_string(
            "Configuration",
            "local-display-path",
            &self.local_display_path,
        );
        key.set_string("Configuration", "remote-id", &self.remote_id);
        key.set_string("Configuration", "remote-path", &self.remote_path);
        key.set_string(
            "Synchronization",
            "direction",
            match self.preferences.direction {
                drivesync_engine::SynchronizationDirection::Bidirectional => "bidirectional",
                drivesync_engine::SynchronizationDirection::DownloadOnly => "download",
                drivesync_engine::SynchronizationDirection::UploadOnly => "upload",
            },
        );
        key.set_boolean(
            "Synchronization",
            "propagate-deletions",
            self.preferences.propagate_deletions,
        );
        key.set_boolean(
            "Synchronization",
            "confirm-deletions",
            self.preferences.confirm_deletions,
        );
        key.to_data().into()
    }
    pub(super) fn decode(account_id: &AccountId, text: &str) -> Result<Self, glib::Error> {
        let key = glib::KeyFile::new();
        key.load_from_data(text, glib::KeyFileFlags::NONE)?;
        let version = key.integer("Configuration", "version")?;
        if !matches!(version, 1 | 2)
            || key.string("Configuration", "account-id")?.as_str() != account_id.0
        {
            return Err(invalid());
        }
        let value = Self {
            preferences: if key.has_group("Synchronization") {
                drivesync_engine::SynchronizationPreferences {
                    direction: match key.string("Synchronization", "direction")?.as_str() {
                        "bidirectional" => {
                            drivesync_engine::SynchronizationDirection::Bidirectional
                        }
                        "download" => drivesync_engine::SynchronizationDirection::DownloadOnly,
                        "upload" => drivesync_engine::SynchronizationDirection::UploadOnly,
                        _ => return Err(invalid()),
                    },
                    propagate_deletions: key.boolean("Synchronization", "propagate-deletions")?,
                    confirm_deletions: key.boolean("Synchronization", "confirm-deletions")?,
                }
            } else {
                drivesync_engine::SynchronizationPreferences::default()
            },
            on_demand: key.boolean("Configuration", "on-demand")?,
            account_id: account_id.clone(),
            local_uri: key.string("Configuration", "local-uri")?.into(),
            local_display_path: if version == 2 {
                key.string("Configuration", "local-display-path")?.into()
            } else {
                crate::services::local_folder::display(
                    key.string("Configuration", "local-uri")?.as_str(),
                )
            },
            remote_id: key.string("Configuration", "remote-id")?.into(),
            remote_path: key.string("Configuration", "remote-path")?.into(),
        };
        if value.remote_id.is_empty()
            || value.remote_path.is_empty()
            || !value.local_uri.starts_with("file://")
            || gio::File::for_uri(&value.local_uri).path().is_none()
            || value.local_display_path.is_empty()
        {
            return Err(invalid());
        }
        Ok(value)
    }
}
pub(super) fn file(id: &AccountId) -> gio::File {
    let name: String = id.0.bytes().map(|b| format!("{b:02x}")).collect();
    gio::File::for_path(
        glib::user_config_dir()
            .join("drivesync/connections")
            .join(format!("{name}.ini")),
    )
}
pub(super) async fn read(
    file: &gio::File,
    id: &AccountId,
) -> Result<Option<Configuration>, glib::Error> {
    match file.load_contents_future().await {
        Ok((bytes, _)) => {
            Configuration::decode(id, std::str::from_utf8(&bytes).map_err(|_| invalid())?).map(Some)
        }
        Err(error) if error.matches(gio::IOErrorEnum::NotFound) => Ok(None),
        Err(error) => Err(error),
    }
}
/// Absence is incomplete setup; unreadable or malformed settings are never absence.
pub(crate) async fn load(id: &AccountId) -> Result<Option<Configuration>, glib::Error> {
    read(&file(id), id).await
}
pub(super) async fn write(file: &gio::File, value: &Configuration) -> Result<(), glib::Error> {
    use std::os::unix::fs::DirBuilderExt;
    let parent = file.parent().and_then(|p| p.path()).ok_or_else(invalid)?;
    gio::spawn_blocking(move || {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(parent)
    })
    .await
    .map_err(|_| invalid())?
    .map_err(|_| {
        glib::Error::new(
            gio::IOErrorEnum::Failed,
            "Could not prepare configuration storage",
        )
    })?;
    file.replace_contents_future(
        value.encode().into_bytes(),
        None,
        false,
        gio::FileCreateFlags::PRIVATE | gio::FileCreateFlags::REPLACE_DESTINATION,
    )
    .await
    .map(|_| ())
    .map_err(|(_, e)| e)
}
/// Called only after the owning account has been disconnected successfully.
pub(crate) async fn remove(id: &AccountId) -> Result<(), glib::Error> {
    crate::services::desktop_integration::configured_root(id, None);
    match file(id).delete_future(glib::Priority::DEFAULT).await {
        Ok(()) => Ok(()),
        Err(e) if e.matches(gio::IOErrorEnum::NotFound) => Ok(()),
        Err(e) => Err(e),
    }
}
