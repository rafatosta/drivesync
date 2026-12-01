//! Contract, projection, privacy and publication tests for the desktop adapter.
use super::contract::{
    AccountMeta, AccountSnapshot, ActionSnapshot, AttentionSnapshot, Content, ProgressSnapshot,
    Snapshot, StepSnapshot,
};
use super::{contract, dbus, projection, publisher, Shared};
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
    time::{Duration, Instant},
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
    drain(&context);
    bus.down();
}

fn view_with_accounts(
    revision: u64,
    ids: &[&str],
    summary: Summary,
    convergence: Convergence,
) -> Arc<EngineView> {
    let mut view = empty_view(summary);
    view.revision = revision;
    for id in ids {
        let account = AccountId((*id).into());
        view.accounts.insert(
            account.clone(),
            Arc::new(AccountView {
                account,
                revision,
                state: state(summary, convergence),
                root: None,
            }),
        );
    }
    Arc::new(view)
}

fn metadata_with(entries: &[(&str, &str)]) -> BTreeMap<AccountId, AccountMeta> {
    entries
        .iter()
        .map(|(id, label)| {
            (
                AccountId((*id).into()),
                AccountMeta {
                    provider: "google".into(),
                    display_name: Some((*label).into()),
                },
            )
        })
        .collect()
}

fn shared_with(
    view: Arc<EngineView>,
    metadata: BTreeMap<AccountId, AccountMeta>,
    details_shared: bool,
) -> Shared {
    let content = projection::project(&view, &metadata, details_shared);
    Shared {
        store: publisher::SnapshotStore::new(content),
        metadata,
        details_shared,
        dbus: None,
        view,
        metadata_request: 0,
        metadata_applied: 0,
        metadata_in_flight: false,
        metadata_examined: None,
        stopped: false,
    }
}

#[test]
fn privacy_changes_update_memory_without_a_bus() {
    let view = view_with_accounts(
        1,
        &["account-a"],
        Summary::Synchronizing,
        Convergence::Pending,
    );
    let mut shared = shared_with(view, metadata_with(&[("account-a", "Work")]), true);
    assert_eq!(
        shared.store.current().content.accounts[0].label.as_deref(),
        Some("Work")
    );

    shared.details_shared = false;
    shared.reproject();
    let snapshot = shared.store.current();
    assert!(!snapshot.content.details_shared);
    assert!(snapshot.content.accounts[0].label.is_none());

    // A delayed metadata completion must project with the current privacy choice.
    let token = shared.begin_metadata_probe().unwrap();
    shared.complete_metadata(token, Some(metadata_with(&[("account-a", "Work")])));
    let snapshot = shared.store.current();
    assert!(!snapshot.content.details_shared);
    assert!(snapshot.content.accounts[0].label.is_none());
}

#[test]
fn stale_metadata_results_are_discarded() {
    let view = view_with_accounts(
        1,
        &["account-a"],
        Summary::Synchronizing,
        Convergence::Pending,
    );
    let mut shared = shared_with(view, BTreeMap::new(), true);

    let older = shared.begin_metadata_probe().unwrap();
    let newer = shared.begin_metadata_probe().unwrap();
    shared.complete_metadata(newer, Some(metadata_with(&[("account-a", "New")])));
    shared.complete_metadata(older, Some(metadata_with(&[("account-a", "Old")])));

    assert_eq!(shared.metadata_applied, newer);
    assert_eq!(
        shared.store.current().content.accounts[0].label.as_deref(),
        Some("New")
    );
}

#[test]
fn roster_refreshes_are_coalesced_and_use_sequence_tokens() {
    let initial = view_with_accounts(0, &["account-b"], Summary::NotStarted, Convergence::Pending);
    let mut shared = shared_with(initial, BTreeMap::new(), false);
    let first = shared.begin_metadata_request().unwrap();
    assert!(shared.begin_metadata_request().is_none());

    let view = view_with_accounts(
        1,
        &["account-a", "account-b"],
        Summary::Synchronizing,
        Convergence::Checking,
    );
    assert!(shared.apply_view(view));

    // The in-flight response predates the new account, so one follow-up is required.
    assert!(
        shared.complete_metadata_request(first, Some(metadata_with(&[("account-b", "Personal")])))
    );
    let second = shared.begin_metadata_request().unwrap();
    assert!(second > first);
    assert!(!shared.complete_metadata_request(
        second,
        Some(metadata_with(&[
            ("account-a", "Work"),
            ("account-b", "Personal")
        ]))
    ));

    let snapshot = shared.store.current();
    assert_eq!(snapshot.content.accounts.len(), 2);
    assert_eq!(
        snapshot.content.accounts[0].provider.as_deref(),
        Some("google")
    );
    assert_eq!(snapshot.content.accounts[0].state, "syncing");
    assert_eq!(snapshot.content.accounts[0].convergence, "checking");
}

#[test]
fn functional_state_is_published_before_optional_metadata() {
    let mut initial = empty_view(Summary::NotStarted);
    initial.revision = 0;
    let mut shared = shared_with(Arc::new(initial), BTreeMap::new(), true);

    let view = view_with_accounts(
        1,
        &["account-a"],
        Summary::Synchronizing,
        Convergence::Checking,
    );
    assert!(shared.apply_view(view));

    let snapshot = shared.store.current();
    assert_eq!(snapshot.content.state, "syncing");
    assert_eq!(snapshot.content.accounts.len(), 1);
    assert!(snapshot.content.accounts[0].label.is_none());
    assert!(snapshot.content.accounts[0].provider.is_none());

    let token = shared.begin_metadata_request().unwrap();
    assert!(!shared.complete_metadata_request(token, Some(metadata_with(&[("account-a", "Work")]))));
    let snapshot = shared.store.current();
    assert_eq!(snapshot.content.accounts[0].label.as_deref(), Some("Work"));
    assert_eq!(
        snapshot.content.accounts[0].provider.as_deref(),
        Some("google")
    );
}

#[test]
fn removed_accounts_are_never_restored_by_pending_metadata() {
    let view = view_with_accounts(
        1,
        &["account-a", "account-b"],
        Summary::Synchronizing,
        Convergence::Pending,
    );
    let metadata = metadata_with(&[("account-a", "Work"), ("account-b", "Personal")]);
    let mut shared = shared_with(view, metadata, true);
    let token = shared.begin_metadata_request().unwrap();

    let view = view_with_accounts(
        2,
        &["account-a"],
        Summary::NeedsAttention,
        Convergence::CannotConfirm,
    );
    assert!(!shared.apply_view(view));
    let snapshot = shared.store.current();
    assert_eq!(snapshot.content.accounts.len(), 1);
    assert_eq!(snapshot.content.accounts[0].id, "account-a");
    assert_eq!(snapshot.content.accounts[0].convergence, "cannot-confirm");
    assert_eq!(snapshot.content.state, "attention");

    assert!(!shared.complete_metadata_request(
        token,
        Some(metadata_with(&[
            ("account-a", "Work"),
            ("account-b", "Personal")
        ]))
    ));
    assert!(!shared.metadata.contains_key(&AccountId("account-b".into())));
    let snapshot = shared.store.current();
    assert_eq!(snapshot.content.accounts.len(), 1);
    assert_eq!(snapshot.content.accounts[0].id, "account-a");
}

#[test]
fn older_engine_revisions_never_replace_newer_ones() {
    let newer = view_with_accounts(
        2,
        &["account-a"],
        Summary::Synchronized,
        Convergence::Confirmed,
    );
    let mut shared = shared_with(newer, BTreeMap::new(), false);
    let older = view_with_accounts(
        1,
        &["account-a"],
        Summary::Synchronizing,
        Convergence::Pending,
    );
    assert!(!shared.apply_view(older));
    assert_eq!(shared.view.revision, 2);
    let snapshot = shared.store.current();
    assert_eq!(snapshot.content.state, "synced");
    assert_eq!(snapshot.content.accounts[0].convergence, "confirmed");
}

#[test]
fn engine_updates_during_privacy_changes_stay_private() {
    let view = view_with_accounts(
        1,
        &["account-a"],
        Summary::Synchronizing,
        Convergence::Pending,
    );
    let mut shared = shared_with(view, metadata_with(&[("account-a", "Work")]), true);
    shared.details_shared = false;

    let view = view_with_accounts(2, &["account-a"], Summary::Checking, Convergence::Checking);
    assert!(!shared.apply_view(view));
    let snapshot = shared.store.current();
    assert_eq!(snapshot.content.state, "checking");
    assert!(!snapshot.content.details_shared);
    assert!(snapshot.content.accounts[0].label.is_none());
}

const DBUS_SERVICE: &str = "org.freedesktop.DBus";
const DBUS_OBJECT: &str = "/org/freedesktop/DBus";
const PROPERTIES_INTERFACE: &str = "org.freedesktop.DBus.Properties";

fn isolated_connection(address: &str) -> gio::DBusConnection {
    gio::DBusConnection::for_address_sync(
        address,
        gio::DBusConnectionFlags::AUTHENTICATION_CLIENT
            | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION,
        None::<&gio::DBusAuthObserver>,
        None::<&gio::Cancellable>,
    )
    .unwrap()
}

fn name_has_owner(
    context: &glib::MainContext,
    connection: &gio::DBusConnection,
    name: &str,
) -> bool {
    let reply = context
        .block_on(connection.call_future(
            Some(DBUS_SERVICE),
            DBUS_OBJECT,
            DBUS_SERVICE,
            "NameHasOwner",
            Some(&(name,).to_variant()),
            Some(glib::VariantTy::new("(b)").expect("valid signature")),
            gio::DBusCallFlags::NONE,
            5_000,
        ))
        .unwrap();
    reply.get::<(bool,)>().unwrap().0
}

/// Lets deferred GIO cleanup (idle callbacks, worker-thread finalization) settle
/// before the next test tears its own isolated bus down.
fn drain(context: &glib::MainContext) {
    let deadline = Instant::now() + Duration::from_millis(200);
    while Instant::now() < deadline {
        while context.iteration(false) {}
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn pump_until(context: &glib::MainContext, mut condition: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if condition() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        while context.pending() {
            context.iteration(false);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn property_get(
    context: &glib::MainContext,
    connection: &gio::DBusConnection,
    destination: &str,
    property: &str,
) -> Result<glib::Variant, glib::Error> {
    context.block_on(connection.call_future(
        Some(destination),
        contract::OBJECT_PATH,
        PROPERTIES_INTERFACE,
        "Get",
        Some(&(contract::INTERFACE, property).to_variant()),
        Some(glib::VariantTy::new("(v)").expect("valid signature")),
        gio::DBusCallFlags::NONE,
        5_000,
    ))
}

#[test]
#[ignore = "requires an isolated session bus"]
fn occupied_name_leaves_no_registration_behind() {
    let bus = gio::TestDBus::new(gio::TestDBusFlags::NONE);
    bus.up();
    let context = glib::MainContext::default();
    let _guard = context.acquire().unwrap();
    let address = bus.bus_address().expect("isolated bus address");
    let server = isolated_connection(&address);
    let client = isolated_connection(&address);
    let name = "com.rtosta.DriveSync.Test.Occupied.Desktop";
    let snapshot = std::rc::Rc::new(std::cell::RefCell::new(sample_snapshot()));

    let first = context
        .block_on(dbus::DbusService::register(
            server.clone(),
            snapshot.clone(),
            name.into(),
        ))
        .unwrap();
    assert!(first.is_owned());
    assert!(name_has_owner(&context, &client, name));

    let second_connection = isolated_connection(&address);
    let second = context.block_on(dbus::DbusService::register(
        second_connection.clone(),
        snapshot,
        name.into(),
    ));
    assert!(second.is_err());
    assert!(first.is_owned());
    assert!(name_has_owner(&context, &client, name));

    let unique = second_connection.unique_name().expect("unique name");
    assert!(property_get(&context, &second_connection, &unique, "ApiVersion").is_err());
    assert!(property_get(&context, &client, name, "ApiVersion").is_ok());

    let _ = server.close_sync(None::<&gio::Cancellable>);
    let _ = second_connection.close_sync(None::<&gio::Cancellable>);
    let _ = client.close_sync(None::<&gio::Cancellable>);
    drain(&context);
    bus.down();
}

#[test]
#[ignore = "requires an isolated session bus"]
fn losing_the_well_known_name_unregisters_the_object() {
    let bus = gio::TestDBus::new(gio::TestDBusFlags::NONE);
    bus.up();
    let context = glib::MainContext::default();
    let _guard = context.acquire().unwrap();
    let address = bus.bus_address().expect("isolated bus address");
    let server = isolated_connection(&address);
    let client = isolated_connection(&address);
    let name = "com.rtosta.DriveSync.Test.Lost.Desktop";
    let snapshot = std::rc::Rc::new(std::cell::RefCell::new(sample_snapshot()));

    let service = context
        .block_on(dbus::DbusService::register(
            server.clone(),
            snapshot,
            name.into(),
        ))
        .unwrap();
    assert!(service.is_owned());
    let unique = service.unique_name().expect("unique name").to_string();
    assert!(property_get(&context, &client, &unique, "ApiVersion").is_ok());

    let reply = context
        .block_on(server.call_future(
            Some(DBUS_SERVICE),
            DBUS_OBJECT,
            DBUS_SERVICE,
            "ReleaseName",
            Some(&(name,).to_variant()),
            Some(glib::VariantTy::new("(u)").expect("valid signature")),
            gio::DBusCallFlags::NONE,
            5_000,
        ))
        .unwrap();
    reply.get::<(u32,)>().unwrap();

    assert!(pump_until(&context, || !service.is_owned()));
    assert!(!name_has_owner(&context, &client, name));
    assert!(property_get(&context, &client, &unique, "ApiVersion").is_err());
    assert!(property_get(&context, &client, name, "ApiVersion").is_err());

    let _ = server.close_sync(None::<&gio::Cancellable>);
    let _ = client.close_sync(None::<&gio::Cancellable>);
    drain(&context);
    bus.down();
}

#[test]
#[ignore = "requires an isolated session bus"]
fn explicit_shutdown_is_idempotent_and_releases_the_name() {
    let bus = gio::TestDBus::new(gio::TestDBusFlags::NONE);
    bus.up();
    let context = glib::MainContext::default();
    let _guard = context.acquire().unwrap();
    let address = bus.bus_address().expect("isolated bus address");
    let server = isolated_connection(&address);
    let client = isolated_connection(&address);
    let name = "com.rtosta.DriveSync.Test.Shutdown.Desktop";
    let snapshot = std::rc::Rc::new(std::cell::RefCell::new(sample_snapshot()));

    let mut service = context
        .block_on(dbus::DbusService::register(
            server.clone(),
            snapshot,
            name.into(),
        ))
        .unwrap();
    let unique = service.unique_name().expect("unique name").to_string();
    assert!(name_has_owner(&context, &client, name));

    context.block_on(service.shutdown());
    assert!(!service.is_owned());
    assert!(!name_has_owner(&context, &client, name));
    assert!(property_get(&context, &client, &unique, "ApiVersion").is_err());

    context.block_on(service.shutdown());
    assert!(!service.is_owned());

    let _ = server.close_sync(None::<&gio::Cancellable>);
    let _ = client.close_sync(None::<&gio::Cancellable>);
    drain(&context);
    bus.down();
}

#[test]
#[ignore = "requires an isolated session bus"]
fn dropping_a_private_connection_releases_its_name_without_blocking() {
    let bus = gio::TestDBus::new(gio::TestDBusFlags::NONE);
    bus.up();
    let context = glib::MainContext::default();
    let _guard = context.acquire().unwrap();
    let address = bus.bus_address().expect("isolated bus address");
    let client = isolated_connection(&address);
    let name = "com.rtosta.DriveSync.Test.Private.Desktop";
    let snapshot = std::rc::Rc::new(std::cell::RefCell::new(sample_snapshot()));

    let service = context
        .block_on(dbus::DbusService::connect(snapshot, name.into(), || {}))
        .unwrap();
    assert!(name_has_owner(&context, &client, name));
    drop(service);
    assert!(pump_until(&context, || !name_has_owner(
        &context, &client, name
    )));

    let _ = client.close_sync(None::<&gio::Cancellable>);
    drain(&context);
    bus.down();
}

#[test]
#[ignore = "requires an isolated session bus"]
fn cancelling_registration_releases_the_object_and_name() {
    let bus = gio::TestDBus::new(gio::TestDBusFlags::NONE);
    bus.up();
    let context = glib::MainContext::default();
    let _guard = context.acquire().unwrap();
    let address = bus.bus_address().expect("isolated bus address");
    let server = isolated_connection(&address);
    let client = isolated_connection(&address);
    let name = "com.rtosta.DriveSync.Test.Cancelled.Desktop";
    let snapshot = std::rc::Rc::new(std::cell::RefCell::new(sample_snapshot()));
    let reached = std::rc::Rc::new(std::cell::Cell::new(false));
    let observed = reached.clone();
    dbus::set_before_request_hook(Box::new(move || observed.set(true)));

    let task = glib::spawn_future_local(dbus::DbusService::register(
        server.clone(),
        snapshot,
        name.into(),
    ));
    assert!(pump_until(&context, || reached.get()));
    task.abort();
    drop(task);

    assert!(pump_until(&context, || !name_has_owner(
        &context, &client, name
    )));
    let unique = server.unique_name().expect("unique name");
    assert!(property_get(&context, &server, &unique, "ApiVersion").is_err());

    let _ = server.close_sync(None::<&gio::Cancellable>);
    let _ = client.close_sync(None::<&gio::Cancellable>);
    drain(&context);
    bus.down();
}

fn missing_metadata_shared() -> std::rc::Rc<std::cell::RefCell<Shared>> {
    std::rc::Rc::new(std::cell::RefCell::new(shared_with(
        view_with_accounts(
            1,
            &["account-a", "account-b"],
            Summary::Synchronizing,
            Convergence::Pending,
        ),
        BTreeMap::new(),
        true,
    )))
}

#[test]
fn automatic_metadata_queries_stop_after_failure_empty_or_partial_response() {
    let context = glib::MainContext::new();
    for response in [
        None,
        Some(BTreeMap::new()),
        Some(metadata_with(&[("account-a", "Work")])),
    ] {
        let shared = missing_metadata_shared();
        let mut queries = 0;
        for revision in 2..102 {
            shared.borrow_mut().apply_view(view_with_accounts(
                revision,
                &["account-a", "account-b"],
                Summary::Synchronizing,
                Convergence::Pending,
            ));
            context.block_on(super::refresh_metadata(&shared, || {
                queries += 1;
                assert!(
                    queries <= 2,
                    "automatic refresh repeated without a roster event"
                );
                std::future::ready(response.clone())
            }));
        }
        assert_eq!(queries, 1);
        assert_eq!(shared.borrow().store.current().content.accounts.len(), 2);
        // An explicit request remains available even after the automatic attempt failed.
        let token = shared.borrow_mut().begin_metadata_probe().unwrap();
        queries += 1;
        shared.borrow_mut().complete_metadata(
            token,
            Some(metadata_with(&[
                ("account-a", "Work"),
                ("account-b", "Personal"),
            ])),
        );
        assert_eq!(queries, 2);
        assert!(!shared.borrow().needs_metadata());
    }
}

#[test]
fn roster_events_reenable_queries_but_each_task_is_bounded() {
    let context = glib::MainContext::new();
    let shared = missing_metadata_shared();
    let mut queries = 0;
    context.block_on(super::refresh_metadata(&shared, || {
        queries += 1;
        std::future::ready(None)
    }));
    assert_eq!(queries, 1);
    shared.borrow_mut().apply_view(view_with_accounts(
        2,
        &["account-a", "account-b", "account-c"],
        Summary::Synchronizing,
        Convergence::Pending,
    ));
    context.block_on(super::refresh_metadata(&shared, || {
        queries += 1;
        let ids = if queries == 2 {
            vec!["account-a", "account-d"]
        } else {
            vec!["account-a", "account-e"]
        };
        shared.borrow_mut().apply_view(view_with_accounts(
            queries,
            &ids,
            Summary::Synchronizing,
            Convergence::Pending,
        ));
        assert!(shared.borrow_mut().begin_metadata_request().is_none());
        std::future::ready(Some(metadata_with(&[("account-a", "Work")])))
    }));
    assert_eq!(queries, 3); // One failed task plus one task with a single complement.
    context.block_on(super::refresh_metadata(&shared, || {
        queries += 1;
        std::future::ready(None)
    }));
    assert_eq!(queries, 3);
    assert!(!shared
        .borrow()
        .metadata
        .contains_key(&AccountId("account-b".into())));
}

#[test]
fn failure_during_roster_change_stops_and_shutdown_discards_completion() {
    let context = glib::MainContext::new();
    for stopped in [false, true] {
        let shared = missing_metadata_shared();
        let mut queries = 0;
        context.block_on(super::refresh_metadata(&shared, || {
            queries += 1;
            shared.borrow_mut().apply_view(view_with_accounts(
                2,
                &["account-c"],
                Summary::Synchronizing,
                Convergence::Pending,
            ));
            shared.borrow_mut().stopped = stopped;
            std::future::ready(if stopped {
                Some(metadata_with(&[("account-c", "Late")]))
            } else {
                None
            })
        }));
        assert_eq!(queries, 1);
        assert!(shared.borrow().metadata.is_empty());
        assert!(shared.borrow_mut().begin_metadata_request().is_none());
    }
}

#[test]
#[ignore = "requires an isolated session bus"]
fn startup_reconciles_before_export_and_after_name_acquisition() {
    let bus = gio::TestDBus::new(gio::TestDBusFlags::NONE);
    bus.up();
    let context = glib::MainContext::default();
    let _guard = context.acquire().unwrap();
    let client = isolated_connection(&bus.bus_address().unwrap());
    let shared = missing_metadata_shared();
    let snapshot = shared.borrow().store.handle();
    let latest = std::rc::Rc::new(std::cell::RefCell::new(shared.borrow().view.clone()));
    let connecting = latest.clone();
    glib::idle_add_local_once(move || {
        *connecting.borrow_mut() =
            view_with_accounts(2, &["account-c"], Summary::Waiting, Convergence::Pending);
    });
    let observed = shared.clone();
    let changed = latest.clone();
    dbus::set_before_request_hook(Box::new(move || {
        // The view changed while connecting and must already be projected at export.
        assert_eq!(observed.borrow().view.revision, 2);
        assert_eq!(
            observed.borrow().store.current().content.accounts[0].id,
            "account-c"
        );
        // Run after RequestName first yields, ahead of dispatch of its reply.
        glib::idle_add_local_full(glib::Priority::HIGH, move || {
            *changed.borrow_mut() = view_with_accounts(
                3,
                &["account-d"],
                Summary::Synchronizing,
                Convergence::Pending,
            );
            observed.borrow_mut().details_shared = false;
            observed.borrow_mut().reproject();
            glib::ControlFlow::Break
        });
    }));
    let name = "com.rtosta.DriveSync.Test.Reconciled.Desktop";
    let mut reads = 0;
    context
        .block_on(super::initialize(&shared, snapshot, name.into(), || {
            reads += 1;
            latest.borrow().clone()
        }))
        .unwrap();
    assert_eq!(reads, 2);
    assert_eq!(shared.borrow().view.revision, 3);
    let reply = property_get(&context, &client, name, "Snapshot").unwrap();
    let actual = reply.child_value(0).as_variant().unwrap();
    let actual = actual.get::<HashMap<String, glib::Variant>>().unwrap();
    assert_eq!(
        actual["revision"].get::<u64>().unwrap(),
        shared.borrow().store.current().revision
    );
    assert_eq!(actual["details_shared"].get::<bool>(), Some(false));
    let accounts = actual["accounts"]
        .get::<Vec<HashMap<String, glib::Variant>>>()
        .unwrap();
    assert_eq!(
        accounts[0]["id"].get::<String>().as_deref(),
        Some("account-d")
    );
    assert!(!shared.borrow().store.current().content.details_shared);
    let revision = shared.borrow().store.current().revision;
    assert!(!shared.borrow_mut().apply_view(view_with_accounts(
        2,
        &["old"],
        Summary::Waiting,
        Convergence::Pending
    )));
    assert_eq!(shared.borrow().store.current().revision, revision);
    drop(shared.borrow_mut().dbus.take());
    let _ = client.close_sync(None::<&gio::Cancellable>);
    drain(&context);
    bus.down();
}

#[test]
fn no_progress_during_roster_change_does_not_retry() {
    let context = glib::MainContext::new();
    let shared = missing_metadata_shared();
    let mut queries = 0;
    context.block_on(super::refresh_metadata(&shared, || {
        queries += 1;
        shared.borrow_mut().apply_view(view_with_accounts(
            2,
            &["account-c"],
            Summary::Waiting,
            Convergence::Pending,
        ));
        std::future::ready(Some(BTreeMap::new()))
    }));
    assert_eq!(queries, 1);
    assert!(shared.borrow_mut().begin_metadata_request().is_none());
}

#[test]
fn dropping_adapter_aborts_pending_metadata_query() {
    let context = glib::MainContext::new();
    context
        .with_thread_default(|| {
            let shared = missing_metadata_shared();
            let queries = std::rc::Rc::new(std::cell::Cell::new(0));
            let observed = queries.clone();
            let pending = shared.clone();
            let task = glib::spawn_future_local(async move {
                super::refresh_metadata(&pending, || {
                    observed.set(observed.get() + 1);
                    std::future::pending()
                })
                .await;
            });
            let service = super::DesktopIntegration {
                shared: shared.clone(),
                task: std::cell::RefCell::new(None),
                metadata_task: std::rc::Rc::new(std::cell::RefCell::new(Some(task))),
            };
            assert!(pump_until(&context, || queries.get() == 1));
            let weak = std::rc::Rc::downgrade(&shared);
            drop(service);
            assert!(shared.borrow().stopped);
            drop(shared);
            assert!(pump_until(&context, || weak.upgrade().is_none()));
            assert_eq!(queries.get(), 1);
        })
        .unwrap();
}

#[test]
#[ignore = "requires an isolated session bus"]
fn cancelling_private_startup_releases_resources() {
    let bus = gio::TestDBus::new(gio::TestDBusFlags::NONE);
    bus.up();
    let context = glib::MainContext::default();
    let _guard = context.acquire().unwrap();
    let client = isolated_connection(&bus.bus_address().unwrap());
    let name = "com.rtosta.DriveSync.Test.PrivateCancelled.Desktop";
    let shared = missing_metadata_shared();
    let snapshot = shared.borrow().store.handle();
    let reached = std::rc::Rc::new(std::cell::Cell::new(false));
    let observed = reached.clone();
    dbus::set_before_request_hook(Box::new(move || observed.set(true)));
    let pending = shared.clone();
    let view = shared.borrow().view.clone();
    let task = glib::spawn_future_local(async move {
        super::initialize(&pending, snapshot, name.into(), || view.clone()).await
    });
    assert!(pump_until(&context, || reached.get()));
    task.abort();
    drop(task);
    assert!(pump_until(&context, || std::rc::Rc::strong_count(&shared) == 1));
    assert!(shared.borrow().dbus.is_none());
    assert!(pump_until(&context, || !name_has_owner(
        &context, &client, name
    )));
    let _ = client.close_sync(None::<&gio::Cancellable>);
    drain(&context);
    bus.down();
}
