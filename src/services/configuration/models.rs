//! Completed account configuration values.
use drivesync_engine::AccountId;
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Configuration {
    pub on_demand: bool,
    pub account_id: AccountId,
    pub local_uri: String,
    pub remote_id: String,
    pub remote_path: String,
}
