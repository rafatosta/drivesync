//! Contract, projection, privacy and publication tests for the desktop adapter.
use super::contract::{
    AccountMeta, AccountSnapshot, ActionSnapshot, AttentionSnapshot, Content, ProgressSnapshot,
    Snapshot, StepSnapshot,
};
use super::{contract, dbus, projection, publisher};
use adw::{
    gtk::{gio, glib},
    prelude::*,
};
use drivesync_engine::{
    sync_view::{
        AccountView, ActivityState, Attention, Convergence, Coverage, EngineView, Functional,
        Lifecycle, Operational, Outcome, Progress, Quantity, State, Summary, Unit,
    },
    AccountId, SynchronizationItem,
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
};

fn state(summary: Summary, convergence: Convergence) -> State {
    State {
        functional: Functional::NotEstablished,
        lifecycle: Lifecycle::Active,
        operational: Operational::Idle,
        convergence,
        available: true,
        attention: Attention::default(),
        summary,
    }
}

fn empty_view(summary: Summary) -> EngineView {
    EngineView {
        revision: 1,
        state: state(summary, Convergence::Unverified),
        accounts: BTreeMap::new(),
        active_accounts: 0,
        working_accounts: 0,
        waiting_accounts: 0,
        attention_accounts: 0,
        actions: Vec::new(),
        featured: None,
        progress: Coverage::Unavailable,
    }
}

fn sample_action(details: bool) -> ActionSnapshot {
    ActionSnapshot {
        id: "1.2.3.4.5".into(),
        kind: "sync.download".into(),
        direction: Some("to-local".into()),
        file_name: details.then(|| "report.pdf".into()),
        state: "running".into(),
        current_step: Some(StepSnapshot {
            id: "1.2.3.4.5:2".into(),
            kind: "step.transfer".into(),
            state: "running".into(),
            progress: ProgressSnapshot {
                kind: "determined".into(),
                unit: Some("bytes-received".into()),
                completed: Some(10),
                total: Some(100),
                bytes_per_second: Some(2_048),
            },
        }),
        progress: ProgressSnapshot {
            kind: "indeterminate".into(),
            unit: None,
            completed: None,
            total: None,
            bytes_per_second: None,
        },
    }
}

fn sample_content(details: bool) -> Content {
    let action = sample_action(details);
    Content {
        state: "syncing".into(),
        progress: "partial".into(),
        accounts: vec![AccountSnapshot {
            id: "opaque-account".into(),
            label: details.then(|| "Work".into()),
            provider: Some("google".into()),
            configured: true,
            state: "syncing".into(),
            convergence: "pending".into(),
            featured: Some(action.clone()),
            actions: vec![action.clone()],
            attention: AttentionSnapshot {
                conflicts: 1,
                failures: 0,
                pending: 2,
                intervention: false,
                unconfirmed_effects: true,
            },
        }],
        active_accounts: 1,
        working_accounts: 1,
        waiting_accounts: 0,
        attention_accounts: 1,
        conflict_count: 1,
        details_shared: details,
        featured: Some(action),
    }
}

fn sample_snapshot() -> Snapshot {
    Snapshot {
        revision: 3,
        updated_at_ms: 1_700_000_000_000,
        content: sample_content(false),
    }
}

#[test]
fn introspection_xml_declares_the_versioned_read_only_properties() {
    let node = gio::DBusNodeInfo::for_xml(contract::INTERFACE_XML).unwrap();
    let interface = node.lookup_interface(contract::INTERFACE).unwrap();
    assert!(interface.lookup_property("ApiVersion").is_some());
    assert!(interface.lookup_property("Snapshot").is_some());
    assert!(interface.lookup_property("Unknown").is_none());
    assert!(contract::INTERFACE_XML.contains("type=\"u\""));
    assert!(contract::INTERFACE_XML.contains("type=\"a{sv}\""));
    assert!(contract::INTERFACE_XML.contains("EmitsChangedSignal"));
    assert!(contract::INTERFACE_XML.contains("value=\"const\""));
}

#[test]
fn snapshot_variant_matches_the_declared_gvariant_model() {
    let variant = sample_snapshot().to_variant();
    assert_eq!(variant.type_().as_str(), "a{sv}");
    let dict = variant.get::<HashMap<String, glib::Variant>>().unwrap();
    assert_eq!(dict["revision"].get::<u64>(), Some(3));
    assert_eq!(dict["updated_at_ms"].get::<u64>(), Some(1_700_000_000_000));
    assert_eq!(dict["state"].get::<String>().as_deref(), Some("syncing"));
    assert_eq!(dict["progress"].get::<String>().as_deref(), Some("partial"));
    assert_eq!(dict["active_accounts"].get::<u32>(), Some(1));
    assert_eq!(dict["working_accounts"].get::<u32>(), Some(1));
    assert_eq!(dict["waiting_accounts"].get::<u32>(), Some(0));
    assert_eq!(dict["attention_accounts"].get::<u32>(), Some(1));
    assert_eq!(dict["conflict_count"].get::<u32>(), Some(1));
    assert_eq!(dict["details_shared"].get::<bool>(), Some(false));
    assert_eq!(dict["accounts"].type_().as_str(), "aa{sv}");
    assert_eq!(dict["featured"].type_().as_str(), "a{sv}");

    let accounts = dict["accounts"]
        .get::<Vec<HashMap<String, glib::Variant>>>()
        .unwrap();
    let account = &accounts[0];
    assert_eq!(
        account["id"].get::<String>().as_deref(),
        Some("opaque-account")
    );
    assert_eq!(
        account["provider"].get::<String>().as_deref(),
        Some("google")
    );
    assert_eq!(account["configured"].get::<bool>(), Some(true));
    assert_eq!(account["actions"].type_().as_str(), "aa{sv}");
    assert_eq!(account["attention"].type_().as_str(), "a{sv}");

    let actions = account["actions"]
        .get::<Vec<HashMap<String, glib::Variant>>>()
        .unwrap();
    let action = &actions[0];
    assert_eq!(
        action["kind"].get::<String>().as_deref(),
        Some("sync.download")
    );
    assert_eq!(
        action["direction"].get::<String>().as_deref(),
        Some("to-local")
    );
    assert_eq!(action["current_step"].type_().as_str(), "a{sv}");
    assert_eq!(action["progress"].type_().as_str(), "a{sv}");

    let step = action["current_step"]
        .get::<HashMap<String, glib::Variant>>()
        .unwrap();
    let progress = step["progress"]
        .get::<HashMap<String, glib::Variant>>()
        .unwrap();
    assert_eq!(
        progress["kind"].get::<String>().as_deref(),
        Some("determined")
    );
    assert_eq!(
        progress["unit"].get::<String>().as_deref(),
        Some("bytes-received")
    );
    assert_eq!(progress["completed"].get::<u64>(), Some(10));
    assert_eq!(progress["total"].get::<u64>(), Some(100));
    assert_eq!(progress["bytes_per_second"].get::<u64>(), Some(2_048));
}

#[test]
fn private_details_are_absent_by_default_and_removed_immediately() {
    let private = sample_content(false);
    assert!(private.accounts[0].label.is_none());
    assert!(private.accounts[0]
        .featured
        .as_ref()
        .unwrap()
        .file_name
        .is_none());
    assert!(private.featured.as_ref().unwrap().file_name.is_none());

    let shared = sample_content(true);
    assert_eq!(shared.accounts[0].label.as_deref(), Some("Work"));
    assert_eq!(
        shared.featured.as_ref().unwrap().file_name.as_deref(),
        Some("report.pdf")
    );

    let mut store = publisher::SnapshotStore::new(shared);
    assert_eq!(store.current().revision, 1);
    let published = store.replace(private.clone()).unwrap();
    assert_eq!(published.revision, 2);
    assert!(!published.content.details_shared);
    assert!(published.content.accounts[0].label.is_none());
    assert!(published.content.accounts[0]
        .featured
        .as_ref()
        .unwrap()
        .file_name
        .is_none());
    assert!(store.replace(private).is_none());
}

#[test]
fn item_names_are_simple_components_without_paths() {
    let item = SynchronizationItem {
        item_id: None,
        local_path: Some(PathBuf::from("folder/subfolder/report.pdf")),
        display_name: None,
        remote_id: None,
    };
    assert_eq!(projection::item_name(&item).as_deref(), Some("report.pdf"));

    let item = SynchronizationItem {
        item_id: None,
        local_path: None,
        display_name: Some("../../secret.txt".into()),
        remote_id: None,
    };
    assert_eq!(projection::item_name(&item).as_deref(), Some("secret.txt"));
    assert!(projection::simple_name("  ").is_none());
}

#[test]
fn action_and_step_identities_are_stable_and_opaque() {
    let first = projection::action_id([1, 2, 3, 4, 5]);
    assert_eq!(first, projection::action_id([1, 2, 3, 4, 5]));
    assert_ne!(first, projection::action_id([1, 2, 3, 4, 6]));
    assert!(!first.contains("file"));
    assert!(!first.contains('/'));
    assert_eq!(
        projection::step_id([1, 2, 3, 4, 5], 2),
        format!("{first}:2")
    );
    assert_ne!(
        projection::step_id([1, 2, 3, 4, 5], 2),
        projection::step_id([1, 2, 3, 4, 5], 3)
    );
}

#[test]
fn progress_preserves_partial_and_indeterminate_measurements() {
    let partial = Progress {
        coverage: Coverage::Partial,
        primary: Some(Quantity {
            unit: Unit::BytesReceived,
            processed: 10,
            total: None,
        }),
        quantities: Vec::new(),
    };
    let projected = projection::project_progress(&partial, Some(2_048));
    assert_eq!(projected.kind, "partial");
    assert_eq!(projected.unit.as_deref(), Some("bytes-received"));
    assert_eq!(projected.completed, Some(10));
    assert_eq!(projected.total, None);
    assert_eq!(projected.bytes_per_second, Some(2_048));

    let indeterminate = Progress {
        coverage: Coverage::Indeterminate,
        primary: None,
        quantities: Vec::new(),
    };
    let projected = projection::project_progress(&indeterminate, None);
    assert_eq!(projected.kind, "indeterminate");
    assert_eq!(projected.unit, None);
    assert_eq!(projected.completed, None);
    assert_eq!(projected.total, None);
    assert_eq!(projected.bytes_per_second, None);
}

#[test]
fn summary_convergence_and_coverage_names_are_stable() {
    for (value, expected) in [
        (Summary::NotStarted, "unconfigured"),
        (Summary::Starting, "initializing"),
        (Summary::Synchronizing, "syncing"),
        (Summary::Checking, "checking"),
        (Summary::Waiting, "waiting"),
        (Summary::NeedsAttention, "attention"),
        (Summary::Synchronized, "synced"),
        (Summary::Unverified, "unverified"),
        (Summary::Stopping, "stopped"),
        (Summary::Stopped, "stopped"),
        (Summary::Unavailable, "unavailable"),
    ] {
        assert_eq!(projection::summary_key(value), expected);
    }
    for (value, expected) in [
        (Convergence::Unverified, "unverified"),
        (Convergence::Checking, "checking"),
        (Convergence::Confirmed, "confirmed"),
        (Convergence::Stale, "stale"),
        (Convergence::Pending, "pending"),
        (Convergence::CannotConfirm, "cannot-confirm"),
    ] {
        assert_eq!(projection::convergence_key(value), expected);
    }
    for (value, expected) in [
        (Coverage::Unavailable, "unavailable"),
        (Coverage::Indeterminate, "indeterminate"),
        (Coverage::Partial, "partial"),
        (Coverage::Determined, "determined"),
    ] {
        assert_eq!(projection::coverage_key(value), expected);
    }
}

#[test]
fn all_supported_units_have_distinct_external_names() {
    let units = [
        Unit::Bytes,
        Unit::BytesRead,
        Unit::BytesReceived,
        Unit::BytesWritten,
        Unit::BytesSubmitted,
        Unit::BytesSubmittedThisAttempt,
        Unit::BytesConfirmed,
        Unit::BytesHashed,
        Unit::Requests,
        Unit::Pages,
        Unit::Items,
        Unit::Ancestors,
        Unit::RecoveryRecords,
        Unit::Records,
        Unit::Files,
        Unit::Observations,
        Unit::EntriesVisited,
        Unit::EntriesCompleted,
        Unit::Directories,
        Unit::SnapshotItems,
        Unit::ChecksumsReused,
        Unit::ItemsCompared,
        Unit::PagesReceived,
        Unit::PagesRequested,
        Unit::ItemsCollected,
        Unit::DirectoriesPending,
        Unit::Changes,
        Unit::ItemsChecked,
        Unit::Queries,
        Unit::Analyses,
        Unit::PlanOperations,
    ];
    let names: HashSet<_> = units.into_iter().map(projection::unit_key).collect();
    assert_eq!(names.len(), units.len());
    assert!(names.contains("bytes"));
    assert!(names.contains("items"));
    assert!(names.contains("files"));
    assert!(names.contains("directories"));
    assert!(names.contains("pages"));
    assert!(names.contains("records"));
    assert!(names.contains("requests"));
}

#[test]
fn empty_engine_view_is_unconfigured_and_has_no_accounts() {
    let view = empty_view(Summary::NotStarted);
    let content = projection::project(&view, &BTreeMap::new(), false);
    assert_eq!(content.state, "unconfigured");
    assert_eq!(content.progress, "unavailable");
    assert!(content.accounts.is_empty());
    assert_eq!(content.active_accounts, 0);
    assert_eq!(content.working_accounts, 0);
    assert_eq!(content.waiting_accounts, 0);
    assert_eq!(content.attention_accounts, 0);
    assert_eq!(content.conflict_count, 0);
    assert!(!content.details_shared);
    assert!(content.featured.is_none());
}

#[test]
fn known_account_without_a_root_is_unconfigured_and_private() {
    let id = AccountId("opaque-account".into());
    let account = AccountView {
        account: id.clone(),
        revision: 1,
        state: state(Summary::NotStarted, Convergence::Unverified),
        root: None,
    };
    let mut view = empty_view(Summary::NotStarted);
    view.accounts.insert(id.clone(), Arc::new(account));
    let mut metadata = BTreeMap::new();
    metadata.insert(
        id,
        AccountMeta {
            provider: "google".into(),
            display_name: Some("Work".into()),
        },
    );

    let private = projection::project(&view, &metadata, false);
    let account = &private.accounts[0];
    assert!(!account.configured);
    assert_eq!(account.state, "unconfigured");
    assert_eq!(account.convergence, "unverified");
    assert_eq!(account.provider.as_deref(), Some("google"));
    assert!(account.label.is_none());
    assert!(account.actions.is_empty());
    assert!(account.featured.is_none());

    let shared = projection::project(&view, &metadata, true);
    assert_eq!(shared.accounts[0].label.as_deref(), Some("Work"));
}

#[test]
fn publication_ignores_redundant_updates_and_keeps_revisions_monotonic() {
    let content = sample_content(false);
    let mut store = publisher::SnapshotStore::new(content.clone());
    assert_eq!(store.current().revision, 1);
    assert!(store.replace(content.clone()).is_none());
    assert_eq!(store.current().revision, 1);

    let mut changed = content.clone();
    changed.state = "synced".into();
    let published = store.replace(changed.clone()).unwrap();
    assert_eq!(published.revision, 2);
    assert!(published.updated_at_ms > 0);
    assert!(store.replace(changed).is_none());
    assert_eq!(store.current().revision, 2);
}

#[test]
fn activity_state_names_preserve_outcomes() {
    for (value, expected) in [
        (ActivityState::Running, "running"),
        (
            ActivityState::Waiting(drivesync_engine::sync_view::WaitReason::Provider),
            "waiting",
        ),
        (ActivityState::Finished(Outcome::Completed), "completed"),
        (ActivityState::Finished(Outcome::Confirmed), "confirmed"),
        (ActivityState::Finished(Outcome::Failed), "failed"),
        (ActivityState::Finished(Outcome::Skipped), "skipped"),
        (ActivityState::Finished(Outcome::Interrupted), "interrupted"),
        (ActivityState::Finished(Outcome::Unconfirmed), "unconfirmed"),
        (
            ActivityState::Finished(Outcome::Inconclusive),
            "inconclusive",
        ),
    ] {
        assert_eq!(projection::activity_key(value), expected);
    }
}

#[test]
#[ignore = "requires an isolated session bus"]
fn serves_properties_and_publishes_changes_on_an_isolated_bus() {
    let bus = gio::TestDBus::new(gio::TestDBusFlags::NONE);
    bus.up();
    let context = glib::MainContext::default();
    let _guard = context.acquire().unwrap();
    let name = "com.rtosta.DriveSync.Test.Desktop";
    let snapshot = std::rc::Rc::new(std::cell::RefCell::new(sample_snapshot()));
    let shared_snapshot = snapshot.clone();
    let address = bus.bus_address().expect("isolated bus address");
    let flags = gio::DBusConnectionFlags::AUTHENTICATION_CLIENT
        | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION;
    let server = gio::DBusConnection::for_address_sync(
        &address,
        flags,
        None::<&gio::DBusAuthObserver>,
        None::<&gio::Cancellable>,
    )
    .unwrap();
    let client = gio::DBusConnection::for_address_sync(
        &address,
        flags,
        None::<&gio::DBusAuthObserver>,
        None::<&gio::Cancellable>,
    )
    .unwrap();
    let service = context
        .block_on(dbus::DbusService::register(
            server.clone(),
            snapshot,
            name.into(),
        ))
        .unwrap();
    assert!(service.is_owned());

    let reply = context
        .block_on(client.call_future(
            Some(name),
            contract::OBJECT_PATH,
            "org.freedesktop.DBus.Properties",
            "Get",
            Some(&(contract::INTERFACE, "ApiVersion").to_variant()),
            Some(glib::VariantTy::new("(v)").expect("valid signature")),
            gio::DBusCallFlags::NONE,
            5_000,
        ))
        .unwrap();
    let (version,) = reply.get::<(glib::Variant,)>().unwrap();
    assert_eq!(version.get::<u32>(), Some(1));

    let reply = context
        .block_on(client.call_future(
            Some(name),
            contract::OBJECT_PATH,
            "org.freedesktop.DBus.Properties",
            "GetAll",
            Some(&(contract::INTERFACE,).to_variant()),
            Some(glib::VariantTy::new("(a{sv})").expect("valid signature")),
            gio::DBusCallFlags::NONE,
            5_000,
        ))
        .unwrap();
    let (properties,) = reply.get::<(HashMap<String, glib::Variant>,)>().unwrap();
    assert_eq!(properties["ApiVersion"].get::<u32>(), Some(1));
    assert_eq!(properties["Snapshot"].type_().as_str(), "a{sv}");

    let reply = context
        .block_on(client.call_future(
            Some(name),
            contract::OBJECT_PATH,
            "org.freedesktop.DBus.Introspectable",
            "Introspect",
            None,
            Some(glib::VariantTy::new("(s)").expect("valid signature")),
            gio::DBusCallFlags::NONE,
            5_000,
        ))
        .unwrap();
    let (xml,) = reply.get::<(String,)>().unwrap();
    assert!(xml.contains(contract::INTERFACE));
    assert!(xml.contains("ApiVersion"));
    assert!(xml.contains("Snapshot"));

    let received = std::rc::Rc::new(std::cell::Cell::new(false));
    let observed = received.clone();
    let subscription = client.subscribe_to_signal(
        None,
        Some("org.freedesktop.DBus.Properties"),
        Some("PropertiesChanged"),
        Some(contract::OBJECT_PATH),
        None,
        gio::DBusSignalFlags::NONE,
        move |signal| {
            let Some((interface, changed, _invalidated)) =
                signal
                    .parameters
                    .get::<(String, HashMap<String, glib::Variant>, Vec<String>)>()
            else {
                return;
            };
            if interface != contract::INTERFACE {
                return;
            }
            let Some(value) = changed.get("Snapshot") else {
                return;
            };
            let Some(dict) = value.get::<HashMap<String, glib::Variant>>() else {
                return;
            };
            if dict.get("revision").and_then(|value| value.get::<u64>()) == Some(4) {
                observed.set(true);
            }
        },
    );
    // Let the bus install the match rule before emitting.
    context.block_on(glib::timeout_future(std::time::Duration::from_millis(100)));
    let mut changed = sample_snapshot();
    changed.revision = 4;
    changed.content.state = "synced".into();
    *shared_snapshot.borrow_mut() = changed.clone();
    service.emit(&changed).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while !received.get() && std::time::Instant::now() < deadline {
        context.iteration(false);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(received.get(), "PropertiesChanged was not observed");
    drop(subscription);

    let reply = context
        .block_on(client.call_future(
            Some(name),
            contract::OBJECT_PATH,
            "org.freedesktop.DBus.Properties",
            "Get",
            Some(&(contract::INTERFACE, "Snapshot").to_variant()),
            Some(glib::VariantTy::new("(v)").expect("valid signature")),
            gio::DBusCallFlags::NONE,
            5_000,
        ))
        .unwrap();
    let (value,) = reply.get::<(glib::Variant,)>().unwrap();
    let dict = value
        .get::<HashMap<String, glib::Variant>>()
        .expect("snapshot dictionary");
    assert_eq!(dict["revision"].get::<u64>(), Some(4));

    drop(service);
    let _ = server.close_sync(None::<&gio::Cancellable>);
    let _ = client.close_sync(None::<&gio::Cancellable>);
    bus.down();
}
