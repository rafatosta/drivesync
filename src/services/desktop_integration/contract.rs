//! Public read-only D-Bus contract and its externally visible value model.
//!
//! The contract intentionally contains only fields derived from the Engine's public
//! synchronization views. Values are opaque keys and numbers; presentation text and
//! sensitive account or item details never enter this module.
use adw::{gtk::glib, prelude::*};
use std::collections::HashMap;

/// Version of the property set exposed by this interface.
pub(crate) const API_VERSION: u32 = 1;
/// Stable object path shared by production and Devel profiles.
pub(crate) const OBJECT_PATH: &str = "/com/rtosta/DriveSync/Desktop";
/// Versioned interface name shared by production and Devel profiles.
pub(crate) const INTERFACE: &str = "com.rtosta.DriveSync.Desktop1";
/// Canonical introspection data embedded in the executable.
pub(crate) const INTERFACE_XML: &str = include_str!("interface.xml");
/// Every profile owns a subname of its native application identity.
pub(crate) const BUS_NAME_SUFFIX: &str = ".Desktop";

/// Builds the profile-specific bus name from the native application identity.
pub(crate) fn bus_name(application_id: &str) -> String {
    format!("{application_id}{BUS_NAME_SUFFIX}")
}

/// Public metadata needed by the projection. Never contains credentials or provider identities.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AccountMeta {
    pub provider: String,
    pub display_name: Option<String>,
}

/// Snapshot content excluding publication revision and timestamp.
///
/// Semantic comparison uses this type so unchanged Engine updates do not produce signals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Content {
    pub state: String,
    pub health: String,
    pub progress: String,
    pub accounts: Vec<AccountSnapshot>,
    pub active_accounts: u32,
    pub working_accounts: u32,
    pub waiting_accounts: u32,
    pub attention_accounts: u32,
    pub conflict_count: u32,
    pub details_shared: bool,
    pub featured: Option<ActionSnapshot>,
}

impl Content {
    fn to_variant(&self) -> HashMap<String, glib::Variant> {
        let mut dict = HashMap::new();
        put(&mut dict, "state", self.state.as_str());
        put(&mut dict, "health", self.health.as_str());
        put(&mut dict, "progress", self.progress.as_str());
        put(
            &mut dict,
            "accounts",
            self.accounts
                .iter()
                .map(AccountSnapshot::as_dict)
                .collect::<Vec<_>>(),
        );
        put(&mut dict, "active_accounts", self.active_accounts);
        put(&mut dict, "working_accounts", self.working_accounts);
        put(&mut dict, "waiting_accounts", self.waiting_accounts);
        put(&mut dict, "attention_accounts", self.attention_accounts);
        put(&mut dict, "conflict_count", self.conflict_count);
        put(&mut dict, "details_shared", self.details_shared);
        if let Some(featured) = &self.featured {
            put(&mut dict, "featured", featured.as_dict());
        }
        dict
    }
}

/// One atomic publication. Revision increases only when `Content` changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Snapshot {
    pub revision: u64,
    pub updated_at_ms: u64,
    pub content: Content,
}

impl Snapshot {
    /// Builds the `a{sv}` value returned by the `Snapshot` property.
    pub(crate) fn to_variant(&self) -> glib::Variant {
        let mut dict = HashMap::new();
        put(&mut dict, "revision", self.revision);
        put(&mut dict, "updated_at_ms", self.updated_at_ms);
        dict.extend(self.content.to_variant());
        dict.to_variant()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AccountSnapshot {
    pub id: String,
    pub label: Option<String>,
    pub provider: Option<String>,
    pub configured: bool,
    pub state: String,
    pub health: String,
    pub convergence: String,
    pub featured: Option<ActionSnapshot>,
    pub actions: Vec<ActionSnapshot>,
    pub attention: AttentionSnapshot,
}

impl AccountSnapshot {
    fn as_dict(&self) -> HashMap<String, glib::Variant> {
        let mut dict = HashMap::new();
        put(&mut dict, "id", self.id.as_str());
        if let Some(label) = &self.label {
            put(&mut dict, "label", label.as_str());
        }
        if let Some(provider) = &self.provider {
            put(&mut dict, "provider", provider.as_str());
        }
        put(&mut dict, "configured", self.configured);
        put(&mut dict, "state", self.state.as_str());
        put(&mut dict, "health", self.health.as_str());
        put(&mut dict, "convergence", self.convergence.as_str());
        if let Some(featured) = &self.featured {
            put(&mut dict, "featured", featured.as_dict());
        }
        put(
            &mut dict,
            "actions",
            self.actions
                .iter()
                .map(ActionSnapshot::as_dict)
                .collect::<Vec<_>>(),
        );
        put(&mut dict, "attention", self.attention.as_dict());
        dict
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ActionSnapshot {
    pub id: String,
    pub kind: String,
    pub direction: Option<String>,
    pub file_name: Option<String>,
    pub state: String,
    pub current_step: Option<StepSnapshot>,
    pub progress: ProgressSnapshot,
}

impl ActionSnapshot {
    fn as_dict(&self) -> HashMap<String, glib::Variant> {
        let mut dict = HashMap::new();
        put(&mut dict, "id", self.id.as_str());
        put(&mut dict, "kind", self.kind.as_str());
        if let Some(direction) = &self.direction {
            put(&mut dict, "direction", direction.as_str());
        }
        if let Some(file_name) = &self.file_name {
            put(&mut dict, "file_name", file_name.as_str());
        }
        put(&mut dict, "state", self.state.as_str());
        if let Some(step) = &self.current_step {
            put(&mut dict, "current_step", step.as_dict());
        }
        put(&mut dict, "progress", self.progress.as_dict());
        dict
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StepSnapshot {
    pub id: String,
    pub kind: String,
    pub state: String,
    pub progress: ProgressSnapshot,
}

impl StepSnapshot {
    fn as_dict(&self) -> HashMap<String, glib::Variant> {
        let mut dict = HashMap::new();
        put(&mut dict, "id", self.id.as_str());
        put(&mut dict, "kind", self.kind.as_str());
        put(&mut dict, "state", self.state.as_str());
        put(&mut dict, "progress", self.progress.as_dict());
        dict
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProgressSnapshot {
    pub kind: String,
    pub unit: Option<String>,
    pub completed: Option<u64>,
    pub total: Option<u64>,
    pub bytes_per_second: Option<u64>,
}

impl ProgressSnapshot {
    fn as_dict(&self) -> HashMap<String, glib::Variant> {
        let mut dict = HashMap::new();
        put(&mut dict, "kind", self.kind.as_str());
        if let Some(unit) = &self.unit {
            put(&mut dict, "unit", unit.as_str());
        }
        if let Some(completed) = self.completed {
            put(&mut dict, "completed", completed);
        }
        if let Some(total) = self.total {
            put(&mut dict, "total", total);
        }
        if let Some(speed) = self.bytes_per_second {
            put(&mut dict, "bytes_per_second", speed);
        }
        dict
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AttentionSnapshot {
    pub conflicts: u32,
    pub failures: u32,
    pub pending: u32,
    pub intervention: bool,
    pub unconfirmed_effects: bool,
}

impl AttentionSnapshot {
    fn as_dict(&self) -> HashMap<String, glib::Variant> {
        let mut dict = HashMap::new();
        put(&mut dict, "conflicts", self.conflicts);
        put(&mut dict, "failures", self.failures);
        put(&mut dict, "pending", self.pending);
        put(&mut dict, "intervention", self.intervention);
        put(&mut dict, "unconfirmed_effects", self.unconfirmed_effects);
        dict
    }
}

fn put<T: ToVariant>(dict: &mut HashMap<String, glib::Variant>, key: &str, value: T) {
    dict.insert(key.to_owned(), value.to_variant());
}
