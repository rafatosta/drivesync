//! Resource projections, request options and their public API contracts.
use super::*;
use serde::{Deserialize, Serialize};

mod about_and_apps;
mod approvals;
mod changes;
mod comments;
mod drives;
mod files;
mod operations;
mod permissions;
mod revisions;

pub use about_and_apps::*;
pub use approvals::*;
pub use changes::*;
pub use comments::*;
pub use drives::*;
pub use files::*;
pub use operations::*;
pub use permissions::*;
pub use revisions::*;

/// Google RequestId identifier.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RequestId(pub String);

/// Explicit partial-write intent. Unchanged fields are omitted by their parent.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum GooglePatch<T> {
    #[default]
    Unchanged,
    Set(T),
    Clear,
}
impl<T> GooglePatch<T> {
    fn is_unchanged(&self) -> bool {
        matches!(self, Self::Unchanged)
    }
}
impl<T: Serialize> Serialize for GooglePatch<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Set(value) => value.serialize(serializer),
            _ => serializer.serialize_none(),
        }
    }
}

/// General pagination options; sent only when supported by a method.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PageOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_size: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fields: Option<FieldMask>,
}

/// General typed page retained by the public contract. Endpoint-specific pages
/// expose their official collection names and completeness fields separately.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GooglePage<T> {
    pub items: Vec<T>,
    pub next_page_token: Option<String>,
}
