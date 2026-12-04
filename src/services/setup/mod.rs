//! In-memory setup choices and cleanup of legacy persisted drafts.
//! New setup does not persist incomplete choices or grant dashboard readiness.
mod draft;
mod validation;
pub(crate) use draft::{discard_draft, SetupDraft};
#[cfg(test)]
pub(crate) use draft::{load_draft, save_draft};
use drivesync_engine::providers;
pub(crate) use providers::{ConnectionMethod, RegisteredProvider};
pub(crate) use validation::check_local_folder;
/// Reads the owning provider catalog, without a second UI registry.
pub(crate) fn list_providers() -> Vec<RegisteredProvider> {
    providers::list_providers()
}

/// Human-readable path; the stored URI preserves non-UTF-8 filename bytes.
pub(crate) fn display_path(uri: &str) -> String {
    super::local_folder::display(uri)
}

#[cfg(test)]
mod tests;
