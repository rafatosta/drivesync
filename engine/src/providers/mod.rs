//! Technical mappings of external service APIs.
//!
//! Each submodule exposes the operations of a single provider. There is no
//! universal provider contract.

pub mod google;

mod registry;
pub use registry::{list_providers, ConnectionMethod, RegisteredProvider};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RemoteKind {
    Binary,
    Directory,
    Workspace,
    RemoteShortcut,
    Unsupported,
}

pub(crate) use google::semantics::{
    kind, revision_order, supported_checksum, valid_checksum, valid_revision,
};

/// Selected once when opening a scanner for an admitted synchronization root.
#[derive(Clone, Copy)]
pub(crate) enum ContentStrategy {
    Google,
}

impl ContentStrategy {
    pub(crate) fn for_provider(id: &crate::ProviderId) -> Option<Self> {
        match id.0.as_str() {
            "google" => Some(Self::Google),
            _ => None,
        }
    }

    pub(crate) fn start(self) -> google::semantics::ContentDigest {
        match self {
            Self::Google => google::semantics::ContentDigest::start(),
        }
    }
}
