//! GKeyFile conversion and atomic preference storage.
use super::{ColorScheme, Preferences};
use adw::gtk::glib;
use std::path::PathBuf;
pub(super) const GROUP: &str = "Preferences";
impl ColorScheme {
    fn key(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    fn from_key(key: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|scheme| scheme.key() == key)
            .unwrap_or_default()
    }
}

impl Preferences {
    fn path() -> PathBuf {
        glib::user_config_dir()
            .join("drivesync")
            .join("preferences.ini")
    }

    /// Reads the stored preferences; any missing or invalid entry uses its default.
    pub(crate) fn load() -> Self {
        let file = glib::KeyFile::new();
        match file.load_from_file(Self::path(), glib::KeyFileFlags::NONE) {
            Ok(_) => Self::from_key_file(&file),
            Err(_) => Self::default(),
        }
    }

    /// Writes the preferences atomically (temporary file and rename).
    pub(crate) fn save(&self) -> Result<(), glib::Error> {
        let path = Self::path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| glib::Error::new(glib::FileError::Failed, &e.to_string()))?;
        }
        glib::file_set_contents(path, self.to_key_file().to_data().as_bytes())
    }

    pub(crate) fn from_key_file(file: &glib::KeyFile) -> Self {
        let defaults = Self::default();
        Self {
            show_extensions_banner: file
                .boolean(GROUP, "show-extensions-banner")
                .unwrap_or(defaults.show_extensions_banner),
            activity_sidebar_visible: file
                .boolean(GROUP, "activity-sidebar-visible")
                .unwrap_or(defaults.activity_sidebar_visible),
            color_scheme: file
                .string(GROUP, "color-scheme")
                .map(|value| ColorScheme::from_key(&value))
                .unwrap_or(defaults.color_scheme),
            keep_running: file
                .boolean(GROUP, "keep-running")
                .unwrap_or(defaults.keep_running),
            notify_on_close: file
                .boolean(GROUP, "notify-on-close")
                .unwrap_or(defaults.notify_on_close),
            share_synchronization_details: file
                .boolean(GROUP, "share-synchronization-details")
                .unwrap_or(defaults.share_synchronization_details),
        }
    }

    pub(crate) fn to_key_file(self) -> glib::KeyFile {
        let file = glib::KeyFile::new();
        file.set_string(GROUP, "color-scheme", self.color_scheme.key());
        file.set_boolean(
            GROUP,
            "activity-sidebar-visible",
            self.activity_sidebar_visible,
        );
        file.set_boolean(GROUP, "show-extensions-banner", self.show_extensions_banner);
        file.set_boolean(GROUP, "keep-running", self.keep_running);
        file.set_boolean(GROUP, "notify-on-close", self.notify_on_close);
        file.set_boolean(
            GROUP,
            "share-synchronization-details",
            self.share_synchronization_details,
        );
        file
    }
}
