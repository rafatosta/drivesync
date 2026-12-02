//! Reusable consumers of immutable public views. GTK ownership stays on the GLib context.
mod activities;
mod activities_data;
mod labels;
mod presentation;
mod sync_operations;

pub(crate) use activities::SyncActivitiesGroup;
pub(crate) use activities_data::ActivitiesTracker;
pub(crate) use sync_operations::presentation as operations_adapter;
pub(in crate::ui::dashboard) use sync_operations::SyncOperationRow;
pub(crate) use sync_operations::SyncOperationsList;

use adw::prelude::*;

fn subtitle(row: &adw::ActionRow, text: &str) {
    if row.subtitle().as_deref().unwrap_or("") != text {
        row.set_subtitle(text);
    }
}
