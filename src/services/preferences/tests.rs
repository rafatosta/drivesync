use super::storage::GROUP;
use super::*;
use adw::gtk::glib;

#[test]
fn round_trips_and_falls_back_to_defaults() {
    let value = Preferences {
        color_scheme: ColorScheme::Dark,
        activity_sidebar_visible: true,
        show_extensions_banner: false,
        keep_running: false,
        notify_on_close: false,
        share_synchronization_details: true,
    };
    assert_eq!(Preferences::from_key_file(&value.to_key_file()), value);
    let invalid = glib::KeyFile::new();
    invalid.set_string(GROUP, "color-scheme", "neon");
    invalid.set_string(GROUP, "notify-on-close", "maybe");
    invalid.set_string(GROUP, "keep-running", "maybe");
    assert_eq!(Preferences::from_key_file(&invalid), Preferences::default());
}
