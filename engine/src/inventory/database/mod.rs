//! Private SQLite storage for Inventory snapshots.

mod connection;
mod lookup;
mod write;

use super::models::{
    InventoryError, InventoryLookup, InventoryLookupResult, InventoryWrite, InventoryWriteResult,
};
use crate::models::AccountId;
use rusqlite::{Connection, OptionalExtension};
use std::path::Path;

use super::models;

/// Account-bound database connection. Consumers receive only typed Inventory methods.
pub(super) struct Database {
    pub(super) account_id: AccountId,
    pub(super) connection: Connection,
}

impl Database {
    /// Opens the hashed account database inside a private directory.
    pub(super) fn open(directory: &Path, account_id: &AccountId) -> Result<Self, InventoryError> {
        if !directory.is_absolute() || account_id.0.trim().is_empty() {
            return Err(InventoryError::InvalidConfiguration);
        }
        connection::ensure_private_directory(directory)?;
        let path = connection::database_path(directory, account_id);
        let db = Self::from_connection(connection::open_connection(&path)?, account_id.clone())?;
        Ok(db)
    }

    fn from_connection(
        connection: Connection,
        account_id: AccountId,
    ) -> Result<Self, InventoryError> {
        connection::initialize(&connection, &account_id)?;
        #[cfg(test)]
        crate::performance::profile::trace(&connection);
        Ok(Self {
            account_id,
            connection,
        })
    }

    /// Additive scope facts: no item conversion or inference from an old baseline is performed.
    pub(super) fn initial_scope(
        &mut self,
        root: &crate::models::SyncRootId,
        identity: &crate::models::LocalIdentity,
        complete: bool,
    ) -> Result<bool, InventoryError> {
        if root.0.is_empty() {
            return Err(InventoryError::InvalidConfiguration);
        }
        let identity =
            serde_json::to_string(identity).map_err(|_| InventoryError::InvalidConfiguration)?;
        let tx = self
            .connection
            .transaction()
            .map_err(|_| InventoryError::Unavailable)?;
        tx.execute(
            "INSERT OR IGNORE INTO inventory_scopes VALUES (?1, ?2, ?3, 0)",
            rusqlite::params![self.account_id.0, root.0, identity],
        )
        .map_err(|_| InventoryError::Unavailable)?;
        let (stored, completed): (String, bool) = tx.query_row("SELECT root_identity, remote_pass_completed FROM inventory_scopes WHERE account_id=?1 AND sync_root_id=?2", rusqlite::params![self.account_id.0, root.0], |r| Ok((r.get(0)?,r.get(1)?))).map_err(|_| InventoryError::Unavailable)?;
        if stored != identity {
            return Err(InventoryError::InvalidConfiguration);
        }
        if complete && !completed {
            tx.execute("UPDATE inventory_scopes SET remote_pass_completed=1 WHERE account_id=?1 AND sync_root_id=?2", rusqlite::params![self.account_id.0, root.0]).map_err(|_| InventoryError::Unavailable)?;
        }
        tx.commit().map_err(|_| InventoryError::Unavailable)?;
        Ok(completed || complete)
    }

    /// Refreshes only the session identity after persistent root admission succeeded.
    pub(super) fn rebind_admitted_scope(
        &mut self,
        root: &crate::models::SyncRootId,
        identity: &crate::models::LocalIdentity,
    ) -> Result<(), InventoryError> {
        let stored: Option<String> = self.connection.query_row(
            "SELECT root_identity FROM inventory_scopes WHERE account_id=?1 AND sync_root_id=?2",
            rusqlite::params![self.account_id.0, root.0], |row| row.get(0),
        ).optional().map_err(|_| InventoryError::Unavailable)?;
        let Some(stored) = stored else {
            return Ok(());
        };
        let previous: crate::models::LocalIdentity =
            serde_json::from_str(&stored).map_err(|_| InventoryError::InvalidConfiguration)?;
        if previous.inode != identity.inode || previous.birth_ns != identity.birth_ns {
            return Err(InventoryError::InvalidConfiguration);
        }
        if previous == *identity {
            return Ok(());
        }
        let current =
            serde_json::to_string(identity).map_err(|_| InventoryError::InvalidConfiguration)?;
        let changed = self.connection.execute(
            "UPDATE inventory_scopes SET root_identity=?3 WHERE account_id=?1 AND sync_root_id=?2 AND root_identity=?4",
            rusqlite::params![self.account_id.0, root.0, current, stored],
        ).map_err(|_| InventoryError::Unavailable)?;
        if changed != 1 {
            return Err(InventoryError::Unavailable);
        }
        Ok(())
    }

    /// Reads one snapshot without treating SQL failures as confirmed absence.
    pub(super) fn lookup(&self, request: InventoryLookup) -> InventoryLookupResult {
        self.lookup_observed(request, &mut None)
    }

    pub(super) fn lookup_observed(
        &self,
        request: InventoryLookup,
        sqlite_failure: &mut Option<super::activity::SqliteFailure>,
    ) -> InventoryLookupResult {
        lookup::lookup(self, request, sqlite_failure)
    }

    /// Enumerates a consistent scoped view, including unseen and pending items.
    #[cfg(test)]
    pub(super) fn enumerate(
        &self,
        query: models::InventoryScopeQuery,
    ) -> Result<Vec<models::InventorySnapshot>, models::InventoryError> {
        self.enumerate_observed(query, None, &mut None)
    }

    pub(super) fn enumerate_observed(
        &self,
        query: models::InventoryScopeQuery,
        mut activity: Option<&mut super::activity::Guard>,
        sqlite_failure: &mut Option<super::activity::SqliteFailure>,
    ) -> Result<Vec<models::InventorySnapshot>, models::InventoryError> {
        if query.account_id != self.account_id || query.sync_root_id.0.trim().is_empty() {
            return Err(models::InventoryError::InvalidConfiguration);
        }
        let mut statement = match self.connection.prepare(
            "SELECT snapshot_json, revision, item_id FROM inventory_items WHERE account_id = ?1 AND sync_root_id = ?2 ORDER BY item_id"
        ) {
            Ok(statement) => statement,
            Err(error) => {
                *sqlite_failure = super::activity::SqliteFailure::classify(&error);
                return Err(models::InventoryError::Unavailable);
            }
        };
        let rows = match statement.query_map(
            rusqlite::params![query.account_id.0, query.sync_root_id.0],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        ) {
            Ok(rows) => rows,
            Err(error) => {
                *sqlite_failure = super::activity::SqliteFailure::classify(&error);
                return Err(models::InventoryError::Unavailable);
            }
        };
        let mut result = Vec::new();
        let mut processed = 0u64;
        for row in rows {
            let (json, revision, item_id) = match row {
                Ok(record) => record,
                Err(error) => {
                    *sqlite_failure = super::activity::SqliteFailure::classify(&error);
                    return Err(models::InventoryError::Unavailable);
                }
            };
            let mut snapshot: models::InventorySnapshot =
                serde_json::from_str(&json).map_err(|_| models::InventoryError::Unavailable)?;
            if snapshot.identity.account_id != query.account_id
                || snapshot.identity.sync_root_id != query.sync_root_id
                || snapshot.identity.item_id.as_ref().map(|id| &id.0) != Some(&item_id)
                || revision <= 0
            {
                return Err(models::InventoryError::Unavailable);
            }
            snapshot.revision = revision as u64;
            result.push(snapshot);
            processed = processed.saturating_add(1);
            if let Some(activity) = activity.as_deref_mut() {
                activity.progress(processed, None);
            }
        }
        Ok(result)
    }

    /// Applies one write in an immediate SQLite transaction.
    #[cfg(test)]
    pub(super) fn write(&mut self, request: InventoryWrite) -> InventoryWriteResult {
        write::write(self, request)
    }

    pub(super) fn write_observed(
        &mut self,
        request: InventoryWrite,
        activity: Option<&mut super::activity::Guard>,
        sqlite_failure: &mut Option<super::activity::SqliteFailure>,
    ) -> (InventoryWriteResult, bool) {
        let mut rolled_back = false;
        let result =
            write::write_observed(self, request, activity, &mut rolled_back, sqlite_failure);
        (result, rolled_back)
    }
}

#[cfg(test)]
mod tests;
