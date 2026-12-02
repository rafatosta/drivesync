use super::portal::{decode, options};
use super::*;
use adw::prelude::*;
use std::collections::HashMap;
#[test]
fn grants_distinguish_background_from_actual_autostart_and_fail_closed() {
    for (code, background, autostart, expected) in [
        (
            0u32,
            true,
            true,
            Grant {
                background: true,
                autostart: true,
            },
        ),
        (
            0,
            true,
            false,
            Grant {
                background: true,
                autostart: false,
            },
        ),
        (0, false, true, Grant::default()),
        (1, true, true, Grant::default()),
        (2, true, true, Grant::default()),
    ] {
        let values = HashMap::from([
            ("background", background.to_variant()),
            ("autostart", autostart.to_variant()),
        ]);
        assert_eq!(decode(&(code, values).to_variant()), expected);
    }
    assert_eq!(decode(&"invalid".to_variant()), Grant::default());
    assert_eq!(
        decode(&(0u32, HashMap::<String, glib::Variant>::new()).to_variant()),
        Grant::default()
    );
}
#[test]
fn every_request_preserves_hidden_autostart_with_an_argument_array() {
    let options = options("test_token");
    assert_eq!(options["autostart"].get::<bool>(), Some(true));
    assert_eq!(
        options["commandline"].get::<Vec<String>>(),
        Some(vec!["drivesync".into(), "--background".into()])
    );
    assert_eq!(options["dbus-activatable"].get::<bool>(), Some(false));
    assert_eq!(
        options["handle_token"].get::<String>().as_deref(),
        Some("test_token")
    );
}
