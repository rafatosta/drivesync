//! Technical client for the Drive, OAuth and OpenID Connect protocols.
mod api;
mod auth;
mod collaboration;
mod conditional;
mod errors;
mod models;
mod mutations;
mod reads;
mod resources;
mod transfers;
mod transport;

pub use api::*;
pub use auth::*;
pub use conditional::GoogleFileSnapshot;
pub use errors::{GoogleApiError, GoogleApiFailure, GoogleResult};
pub use models::*;
pub use resources::*;
pub use transfers::*;
pub use transport::{GoogleClientLimits, GoogleDriveClient};

#[cfg(test)]
mod tests;
