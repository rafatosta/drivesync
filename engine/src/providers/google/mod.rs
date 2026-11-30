//! Google Drive v3, desktop OAuth, OpenID Connect and Google-specific Engine adapters.
//!
//! The public client maps individual protocol operations. Private observation and browsing
//! adapters consume that client. Accounts and Operations compile the access and execution
//! sources in this directory within their respective privacy boundaries.
//! Permanent deletion is disabled locally. Network operations use bounded async HTTP on Tokio.

mod api;
mod client;
mod collaboration;
mod conditional;
pub use conditional::GoogleFileSnapshot;
mod downloads;
mod errors;
pub(crate) mod folders;
mod models;
mod mutations;
mod oauth;
mod oauth_models;
pub(crate) mod observation;
mod reads;
mod resources;
pub(crate) mod semantics;
mod uploads;
pub(crate) mod workspace;

pub use api::*;
pub use client::{GoogleClientLimits, GoogleDriveClient};
pub(crate) use downloads::ContentVerification;
pub use downloads::{GoogleByteRange, GoogleByteStream, GoogleDownloadStream};
pub use errors::{GoogleApiError, GoogleApiFailure, GoogleResult};
pub use models::*;
pub use oauth_models::*;
pub use resources::*;
pub use uploads::{GoogleUploadChunk, GoogleUploadProgress, GoogleUploadSession};

#[cfg(test)]
mod tests;
