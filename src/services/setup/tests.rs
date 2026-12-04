use super::draft::draft_file;
use super::*;
use adw::gtk::{gio, glib};
use drivesync_engine::AccountId;
use gio::prelude::*;
#[test]
fn local_folder_validation_checks_directory_type_and_current_access() {
    let path = std::env::temp_dir().join(format!(
        "drivesync-configuration-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&path).unwrap();
    let file = path.join("document.txt");
    std::fs::write(&file, b"preserved").unwrap();
    let link = path.join("directory-link");
    std::os::unix::fs::symlink(&path, &link).unwrap();
    let context = glib::MainContext::new();
    context
        .with_thread_default(|| {
            context.block_on(async {
                assert!(
                    check_local_folder(gio::File::for_path(&path).uri().as_str())
                        .await
                        .is_ok()
                );
                for invalid in [&file, &link, &path.join("missing")] {
                    assert!(
                        check_local_folder(gio::File::for_path(invalid).uri().as_str())
                            .await
                            .is_err()
                    );
                }
                assert!(check_local_folder("https://example.invalid/folder")
                    .await
                    .is_err());
            })
        })
        .unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), b"preserved");
    std::fs::remove_dir_all(path).unwrap();
}
#[test]
fn draft_round_trip_preserves_uri_without_completing_setup() {
    let draft = SetupDraft {
        local_uri: Some("file:///tmp/with%20spaces/%FF".into()),
    };
    assert_eq!(SetupDraft::decode(&draft.encode()).unwrap(), draft);
    assert!(SetupDraft::decode("[broken").is_err());
}
#[test]
fn account_identifiers_cannot_change_draft_directory() {
    let file = draft_file(&AccountId("../../other/account".into()));
    assert_eq!(
        file.parent().unwrap().path().unwrap(),
        glib::user_config_dir().join("drivesync/setup")
    );
}
