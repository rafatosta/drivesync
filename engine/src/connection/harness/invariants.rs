//! Reusable invariants over the real local tree, the simulated remote and the Inventory.
use super::{drive::Endpoint, Harness};
use crate::inventory::models::OperationState;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone)]
pub(crate) struct Violation {
    pub invariant: &'static str,
    pub detail: String,
}
impl std::fmt::Display for Violation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.invariant, self.detail)
    }
}
fn violation(invariant: &'static str, detail: impl Into<String>) -> Violation {
    Violation {
        invariant,
        detail: detail.into(),
    }
}

/// The newest operation of an item when it is not confirmed. Older failed or interrupted
/// attempts that a later operation superseded are history, not unfinished work.
pub(crate) fn unfinished(
    item: &crate::inventory::models::InventorySnapshot,
) -> Option<&crate::inventory::models::PendingOperation> {
    item.pending_operations
        .iter()
        .enumerate()
        .max_by_key(|(index, op)| (op.created_at.unix_millis, *index))
        .map(|(_, op)| op)
        .filter(|op| op.state != OperationState::Confirmed)
}

/// Invariants that must hold once an account has converged and no impediment is expected.
pub(crate) fn check(h: &Harness, label: &str) -> Vec<Violation> {
    let acct = h.acct(label);
    let mut out = Vec::new();

    // Content integrity and absence of silent loss or unplanned duplication.
    let local = acct.local.tree();
    let remote = acct.remote.tree(&acct.remote_root);
    if local != remote {
        let l: BTreeSet<_> = local.iter().collect();
        let r: BTreeSet<_> = remote.iter().collect();
        out.push(violation(
            "tree-equality",
            format!(
                "only local: {:?}; only remote: {:?}",
                l.difference(&r)
                    .map(|e| (&e.path, e.size))
                    .collect::<Vec<_>>(),
                r.difference(&l)
                    .map(|e| (&e.path, e.size))
                    .collect::<Vec<_>>()
            ),
        ));
    }
    let mut seen = BTreeSet::new();
    for entry in &remote {
        if !seen.insert(&entry.path) {
            out.push(violation(
                "no-duplicates",
                format!("remote path {} appears twice", entry.path),
            ));
        }
    }
    let leftovers: Vec<_> = acct
        .local
        .private_entries()
        .into_iter()
        .filter(|n| n.starts_with(".drivesync-transfer-"))
        .collect();
    if !leftovers.is_empty() {
        out.push(violation("no-staging-leftovers", format!("{leftovers:?}")));
    }

    // Inventory: every durable fact agrees with the two real worlds.
    let inventory = h.inventory(label);
    let root = acct.local.root.clone();
    let relative = |path: &std::path::Path| -> String {
        path.strip_prefix(&root)
            .unwrap_or(path)
            .to_string_lossy()
            .into_owned()
    };
    let mut by_remote: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for item in &inventory {
        if let Some(op) = unfinished(item) {
            out.push(violation(
                "no-unconfirmed-operations",
                format!(
                    "{:?} is {:?} for {:?}",
                    op.action, op.state, item.local_path
                ),
            ));
        }
        if item.prior_conflict.as_ref().is_some_and(|c| !c.resolved) {
            out.push(violation(
                "no-unresolved-conflict",
                format!("{:?}", item.local_path),
            ));
        }
        if let Some(path) = &item.local_path {
            if !path.starts_with(&root) && path.is_absolute() {
                out.push(violation(
                    "account-isolation",
                    format!("inventory path {path:?} escapes {root:?}"),
                ));
            }
        }
        if let (Some(remote_id), Some(path)) = (&item.identity.remote_id, &item.local_path) {
            by_remote
                .entry(remote_id.0.clone())
                .or_default()
                .push(relative(path));
        }
    }
    // Deletion is only ever trashing: whatever the Inventory ever paired must still exist remotely.
    for item in &inventory {
        if let Some(id) = &item.identity.remote_id {
            if !acct.remote.exists(&id.0) {
                out.push(violation(
                    "no-permanent-deletion",
                    format!("remote {} vanished", id.0),
                ));
            }
        }
    }
    let index = acct.remote.index(&acct.remote_root);
    for (path, id) in &index {
        match by_remote.get(id) {
            None => out.push(violation(
                "identity-correspondence",
                format!("remote {id} at {path} has no Inventory item"),
            )),
            Some(paths) if paths.len() != 1 || &paths[0] != path => out.push(violation(
                "identity-correspondence",
                format!("remote {id} at {path} maps to local {paths:?}"),
            )),
            _ => {}
        }
    }
    let live: BTreeSet<_> = index.iter().map(|(_, id)| id.clone()).collect();
    for (id, paths) in &by_remote {
        if !live.contains(id) && paths.iter().any(|p| acct.local.exists(p)) {
            out.push(violation(
                "identity-correspondence",
                format!("Inventory pairs vanished remote {id} with existing local {paths:?}"),
            ));
        }
    }
    // Local identity recorded in the baseline must be the file that is actually there.
    for item in &inventory {
        let (Some(path), Some(local_state)) = (&item.local_path, &item.baseline.local) else {
            continue;
        };
        let rel = relative(path);
        if let crate::models::Evidence::Known(identity) = &local_state.identity {
            if acct.local.exists(&rel) && acct.local.inode(&rel) != identity.inode {
                out.push(violation(
                    "local-identity",
                    format!(
                        "{rel} inode {} differs from baseline {}",
                        acct.local.inode(&rel),
                        identity.inode
                    ),
                ));
            }
        }
    }
    out
}

/// Counts of work already done, to prove later that monitoring produced none.
#[derive(Debug, PartialEq, Eq, Clone)]
pub(crate) struct Work {
    pub provider_mutations: usize,
    pub transfers: usize,
    pub creates: usize,
    pub updates: usize,
    pub local_tree: usize,
    pub local_ids: Vec<u64>,
}
impl Work {
    pub fn capture(h: &Harness, label: &str) -> Self {
        let l = &h.acct(label).local;
        Self {
            provider_mutations: h.api_mutations(label).len(),
            transfers: h.requests(label, Endpoint::Download)
                + h.requests(label, Endpoint::UploadChunk),
            creates: h.requests(label, Endpoint::Create) + h.requests(label, Endpoint::UploadStart),
            updates: h.requests(label, Endpoint::Update),
            local_tree: l.tree().len(),
            local_ids: l
                .tree()
                .iter()
                .filter(|e| !e.directory)
                .map(|e| l.inode(&e.path))
                .collect(),
        }
    }
}
