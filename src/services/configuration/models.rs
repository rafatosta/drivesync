//! Completed account configuration values.
use drivesync_engine::AccountId;
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Configuration {
    pub on_demand: bool,
    pub preferences: drivesync_engine::SynchronizationPreferences,
    pub account_id: AccountId,
    /// URI whose path is accessible to the Engine inside the sandbox.
    pub local_uri: String,
    /// Native path retained for user-facing presentation only.
    pub local_display_path: String,
    pub remote_id: String,
    pub remote_path: String,
}
