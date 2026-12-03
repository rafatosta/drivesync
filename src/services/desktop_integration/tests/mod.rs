//! Contract, projection, privacy and publication tests for the desktop adapter.
use super::contract::{
    AccountMeta, AccountSnapshot, ActionSnapshot, AttentionSnapshot, Content, ProgressSnapshot,
    Snapshot, StepSnapshot,
};
use super::{
    contract as contract_impl, dbus, projection as projection_impl, publisher as publisher_impl,
    Shared,
};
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

use super::{lifecycle::initialize, metadata::refresh_metadata, DesktopIntegration};
mod contract;
mod integration;
mod projection;
mod publisher;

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
        health: "pending".into(),
        progress: "partial".into(),
        accounts: vec![AccountSnapshot {
            id: "opaque-account".into(),
            label: details.then(|| "Work".into()),
            provider: Some("google".into()),
            configured: true,
            state: "syncing".into(),
            health: "pending".into(),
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
    let content = projection_impl::project(&view, &metadata, details_shared);
    Shared {
        store: publisher_impl::SnapshotStore::new(content),
        roots: super::files::empty(),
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
        contract_impl::OBJECT_PATH,
        PROPERTIES_INTERFACE,
        "Get",
        Some(&(contract_impl::INTERFACE, property).to_variant()),
        Some(glib::VariantTy::new("(v)").expect("valid signature")),
        gio::DBusCallFlags::NONE,
        5_000,
    ))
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
