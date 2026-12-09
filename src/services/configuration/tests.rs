use super::storage::read;
use super::*;
use adw::gtk::glib;
use drivesync_engine::AccountId;
use gio::prelude::*;
fn fixture() -> Configuration {
    Configuration {
        on_demand: false,
        preferences: Default::default(),
        account_id: AccountId("fixture/account".into()),
        local_uri: "file:///tmp/with%20spaces".into(),
        local_display_path: "/tmp/with spaces".into(),
        remote_id: "opaque:/folder".into(),
        remote_path: "My Drive / Folder".into(),
    }
}
#[test]
fn completed_record_rejects_legacy_drafts_wrong_accounts_and_invalid_fields() {
    let value = fixture();
    assert_eq!(
        Configuration::decode(&value.account_id, &value.encode()).unwrap(),
        value
    );
    assert!(Configuration::decode(&AccountId("other".into()), &value.encode()).is_err());
    assert!(Configuration::decode(&value.account_id, "[Setup]\nlocal-uri=file:///tmp").is_err());
    let v1 = value
        .encode()
        .replace("version=2", "version=1")
        .replace("local-display-path=/tmp/with spaces\n", "");
    let migrated = Configuration::decode(&value.account_id, &v1).unwrap();
    assert_eq!(migrated.local_uri, value.local_uri);
    assert_eq!(migrated.local_display_path, "/tmp/with spaces");
    for bad in [
        Configuration {
            remote_id: String::new(),
            ..value.clone()
        },
        Configuration {
            local_uri: "https://example.invalid".into(),
            ..value.clone()
        },
    ] {
        assert!(Configuration::decode(&bad.account_id, &bad.encode()).is_err());
    }
    assert!(file(&AccountId("../../escape".into()))
        .basename()
        .unwrap()
        .to_str()
        .unwrap()
        .starts_with("2e2e2f"));
}
#[test]
fn completed_records_replace_atomically_and_corruption_is_not_absence() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!(
        "drivesync-completion-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let path = dir.join("connections/account.ini");
    let file = gio::File::for_path(&path);
    let context = glib::MainContext::new();
    context
        .with_thread_default(|| {
            context.block_on(async {
                let mut value = fixture();
                assert!(read(&file, &value.account_id).await.unwrap().is_none());
                write(&file, &value).await.unwrap();
                assert_eq!(
                    read(&file, &value.account_id).await.unwrap(),
                    Some(value.clone())
                );
                value.remote_id = "new-id".into();
                write(&file, &value).await.unwrap();
                assert_eq!(
                    read(&file, &value.account_id)
                        .await
                        .unwrap()
                        .unwrap()
                        .remote_id,
                    "new-id"
                );
                assert_eq!(
                    std::fs::metadata(&path).unwrap().permissions().mode() & 0o077,
                    0
                );
                std::fs::write(&path, "broken").unwrap();
                assert!(read(&file, &value.account_id).await.is_err());
            })
        })
        .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}
#[test]
fn final_validation_rejects_an_absent_account_without_persisting_choices() {
    let dir = std::env::temp_dir().join(format!(
        "drivesync-validation-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let context = glib::MainContext::new();
    context
        .with_thread_default(|| {
            context.block_on(async {
                let engine = Engine::open(drivesync_engine::EngineConfig {
                    data_directory: dir.clone(),
                    application_id: "com.rtosta.ConfigurationFixture".into(),
                    google_oauth_file: None,
                })
                .await
                .unwrap();
                let target = gio::File::for_path(dir.join("completed/record.ini"));
                let mut original = fixture();
                original.local_uri = gio::File::for_path(&dir).uri().into();
                original.local_display_path = dir.to_string_lossy().into_owned();
                write(&target, &original).await.unwrap();
                let mut changed = original.clone();
                changed.remote_id = "different-folder".into();
                let result = save_checked_to(&engine, changed, &target, Some("Work")).await;
                assert_eq!(
                    result.unwrap_err(),
                    gettext("Authorize your account before completing setup.")
                );
                assert_eq!(
                    read(&target, &original.account_id).await.unwrap(),
                    Some(original)
                );
            })
        })
        .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}
/// UI fixtures may seed already completed records without touching real accounts.
pub(crate) async fn seed(value: &Configuration) {
    write(&file(&value.account_id), value).await.unwrap();
}

#[test]
fn on_demand_is_explicitly_persisted_without_legacy_defaults() {
    let mut configuration = fixture();
    for enabled in [false, true] {
        configuration.on_demand = enabled;
        assert_eq!(
            Configuration::decode(&configuration.account_id, &configuration.encode()).unwrap(),
            configuration
        );
    }
    let without_policy = configuration
        .encode()
        .lines()
        .filter(|line| !line.starts_with("on-demand="))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(Configuration::decode(&configuration.account_id, &without_policy).is_err());
}

#[test]
fn new_and_restored_scopes_use_the_internal_effect_limit() {
    let new = fixture();
    let restored = Configuration::decode(&new.account_id, &new.encode()).unwrap();
    for config in [new, restored] {
        let request = synchronization::request(&config).unwrap();
        assert_eq!(request.max_concurrent_operations.get(), 4);
        assert_eq!(request.account_id, config.account_id);
        assert_eq!(request.on_demand, config.on_demand);
        assert_eq!(
            request.local_root,
            std::path::PathBuf::from("/tmp/with spaces")
        );
        assert_eq!(request.remote_root_id.0, config.remote_id);
    }
}

#[test]
fn account_policy_round_trips_atomically_and_invalid_values_are_rejected() {
    use drivesync_engine::{
        SynchronizationDirection as Direction, SynchronizationPreferences as Policy,
    };
    let mut value = fixture();
    assert_eq!(value.preferences, Policy::default());
    for direction in [
        Direction::Bidirectional,
        Direction::DownloadOnly,
        Direction::UploadOnly,
    ] {
        value.preferences = Policy {
            direction,
            propagate_deletions: false,
            confirm_deletions: false,
        };
        value.on_demand = true;
        assert_eq!(
            Configuration::decode(&value.account_id, &value.encode()).unwrap(),
            value
        );
    }
    assert!(Configuration::decode(
        &value.account_id,
        &value
            .encode()
            .replace("direction=upload", "direction=invalid")
    )
    .is_err());
    assert!(Configuration::decode(
        &value.account_id,
        &value
            .encode()
            .replace("confirm-deletions=false", "confirm-deletions=invalid")
    )
    .is_err());
}

#[test]
fn missing_optional_policy_uses_safe_defaults_without_changing_roots() {
    let value = fixture();
    let text = value.encode();
    let existing = text.split("[Synchronization]").next().unwrap();
    let decoded = Configuration::decode(&value.account_id, existing).unwrap();
    assert_eq!(decoded.local_uri, value.local_uri);
    assert_eq!(decoded.remote_id, value.remote_id);
    assert_eq!(
        decoded.preferences,
        drivesync_engine::SynchronizationPreferences::default()
    );
}

#[test]
fn restored_portal_configuration_keeps_engine_path_separate_from_native_display() {
    let mut value = fixture();
    value.local_uri = "file:///run/flatpak/doc/grant/Drive".into();
    value.local_display_path = "/home/user/Drive".into();
    let restored = Configuration::decode(&value.account_id, &value.encode()).unwrap();
    assert_eq!(
        synchronization::request(&restored).unwrap().local_root,
        std::path::Path::new("/run/flatpak/doc/grant/Drive")
    );
    value.local_display_path = "/untrusted/presentation".into();
    assert_eq!(
        synchronization::request(&value).unwrap().local_root,
        std::path::Path::new("/run/flatpak/doc/grant/Drive")
    );
}
