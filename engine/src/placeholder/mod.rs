//! Versioned, inert local references to content held by a provider.
//!
//! A descriptor is an untrusted hint, never authorization to access a remote object or
//! proof of an Inventory association. Activation must resolve its complete scope and
//! item identity through the Engine before admitting an operation. Paths and URLs are
//! deliberately absent: destinations come from current scoped observations.
use crate::models::{AccountId, ItemId, ProviderId, RemoteId, SyncRootId};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const MAGIC: &[u8] = b"DriveSync placeholder\n";
const VERSION: u32 = 1;
/// Maximum serialized descriptor size accepted during activation.
pub const MAX_DESCRIPTOR_BYTES: usize = 16 * 1024;

/// How a provider obtains conventional content. Export is not a reverse import promise.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "method", deny_unknown_fields)]
pub enum ContentSource {
    Download,
    Export { mime_type: String },
}

/// Complete logical scope retained when a placeholder is renamed, moved or copied.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlaceholderIdentity {
    pub account_id: AccountId,
    pub provider_id: ProviderId,
    pub sync_root_id: SyncRootId,
    pub item_id: ItemId,
    pub remote_id: RemoteId,
}

/// Validated descriptor. The local filename is not part of the remote identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placeholder {
    identity: PlaceholderIdentity,
    source: ContentSource,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    version: u32,
    identity: PlaceholderIdentity,
    source: ContentSource,
}

/// Malformed input stays a recoverable local file; it must never trigger a transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceholderError {
    InvalidFormat,
    UnsupportedVersion,
    InvalidIdentity,
    InvalidSource,
    TooLarge,
    InvalidName,
    ScopeMismatch,
}
impl std::fmt::Display for PlaceholderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Invalid DriveSync placeholder: {self:?}")
    }
}
impl std::error::Error for PlaceholderError {}

impl Placeholder {
    pub fn new(
        identity: PlaceholderIdentity,
        source: ContentSource,
    ) -> Result<Self, PlaceholderError> {
        let value = Self { identity, source };
        value.validate()?;
        if value.encode()?.len() > MAX_DESCRIPTOR_BYTES {
            return Err(PlaceholderError::TooLarge);
        }
        Ok(value)
    }

    pub fn identity(&self) -> &PlaceholderIdentity {
        &self.identity
    }

    pub fn source(&self) -> &ContentSource {
        &self.source
    }

    fn validate(&self) -> Result<(), PlaceholderError> {
        let id = &self.identity;
        if [
            &id.account_id.0,
            &id.provider_id.0,
            &id.sync_root_id.0,
            &id.item_id.0,
            &id.remote_id.0,
        ]
        .iter()
        .any(|s| s.trim().is_empty() || s.len() > 2048 || s.chars().any(char::is_control))
        {
            return Err(PlaceholderError::InvalidIdentity);
        }
        if let ContentSource::Export { mime_type } = &self.source {
            let Some((kind, subtype)) = mime_type.split_once('/') else {
                return Err(PlaceholderError::InvalidSource);
            };
            let token = |s: &str| {
                !s.is_empty()
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"!#$&^_.+-".contains(&b))
            };
            if !token(kind) || !token(subtype) || mime_type.len() > 255 {
                return Err(PlaceholderError::InvalidSource);
            }
        }
        Ok(())
    }

    pub fn encode(&self) -> Result<Vec<u8>, PlaceholderError> {
        self.validate()?;
        let mut bytes = MAGIC.to_vec();
        serde_json::to_writer(
            &mut bytes,
            &Envelope {
                version: VERSION,
                identity: self.identity.clone(),
                source: self.source.clone(),
            },
        )
        .map_err(|_| PlaceholderError::InvalidFormat)?;
        bytes.push(b'\n');
        if bytes.len() > MAX_DESCRIPTOR_BYTES {
            return Err(PlaceholderError::TooLarge);
        }
        Ok(bytes)
    }

    /// Parse bounded bytes, requiring a magic header, exact schema and supported version.
    /// Neither a `.dsync` suffix alone nor arbitrary JSON identifies a placeholder.
    pub fn decode(bytes: &[u8]) -> Result<Self, PlaceholderError> {
        if bytes.len() > MAX_DESCRIPTOR_BYTES {
            return Err(PlaceholderError::TooLarge);
        }
        let json = bytes
            .strip_prefix(MAGIC)
            .ok_or(PlaceholderError::InvalidFormat)?;
        let envelope: Envelope =
            serde_json::from_slice(json).map_err(|_| PlaceholderError::InvalidFormat)?;
        if envelope.version != VERSION {
            return Err(PlaceholderError::UnsupportedVersion);
        }
        Self::new(envelope.identity, envelope.source)
    }

    /// Validate against trusted Inventory identity, including account, root and provider.
    /// This still requires current path, source, revision and destination preconditions.
    pub fn check_identity(&self, expected: &PlaceholderIdentity) -> Result<(), PlaceholderError> {
        if &self.identity != expected {
            return Err(PlaceholderError::ScopeMismatch);
        }
        Ok(())
    }
}

/// Append the suffix without interpreting or discarding the original extension.
/// The resulting component must fit the filesystem name limit used by Engine projections.
pub fn placeholder_path(content: &Path) -> Result<PathBuf, PlaceholderError> {
    let name = content.file_name().ok_or(PlaceholderError::InvalidName)?;
    let text = name.to_str().ok_or(PlaceholderError::InvalidName)?;
    if !crate::projections::valid_name(text) || text.len() + ".dsync".len() > 255 {
        return Err(PlaceholderError::InvalidName);
    }
    let mut name = name.to_os_string();
    name.push(".dsync");
    Ok(content.with_file_name(name))
}

/// Strip exactly one suffix. This calculates a candidate, never grants publication permission.
pub fn content_path(placeholder: &Path) -> Result<PathBuf, PlaceholderError> {
    let name = placeholder
        .file_name()
        .and_then(|v| v.to_str())
        .ok_or(PlaceholderError::InvalidName)?;
    let name = name
        .strip_suffix(".dsync")
        .ok_or(PlaceholderError::InvalidName)?;
    if !crate::projections::valid_name(name) {
        return Err(PlaceholderError::InvalidName);
    }
    Ok(placeholder.with_file_name(name))
}

#[cfg(test)]
mod tests;
