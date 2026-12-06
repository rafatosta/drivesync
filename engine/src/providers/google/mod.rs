//! Google Drive v3, desktop OAuth, OpenID Connect and Google-specific Engine adapters.
//!
//! The public client maps individual protocol operations. Private observation and browsing
//! adapters consume that client. Accounts and Operations compile the access and execution
//! sources in this directory within their respective privacy boundaries.
//! Permanent deletion is disabled locally. Network operations use bounded async HTTP on Tokio.

mod client;
pub use client::*;

mod documents;
pub use documents::{GoogleDocumentExport, GoogleDocumentRepresentations};

pub(crate) mod folders;
pub(crate) mod observation;
pub(crate) mod semantics;
pub(crate) mod workspace;
pub use workspace::{reference_type as native_reference_type, NativeReferenceType};
