//! Pure interpretations of Drive metadata used in synchronization evidence.
use super::GoogleFileCapabilities;
use crate::models::{Checksum, Evidence, RemoteCapabilities};
use crate::providers::RemoteKind;

pub(crate) fn revision_order(current: u64, baseline: u64) -> std::cmp::Ordering {
    current.cmp(&baseline)
}

pub(crate) fn valid_revision(version: u64) -> bool {
    version > 0
}

pub(crate) fn supported_checksum(hash: &Checksum) -> bool {
    hash.algorithm == "sha256"
}

pub(crate) fn valid_digest(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub(crate) fn valid_checksum(checksum: &Checksum) -> bool {
    supported_checksum(checksum) && valid_digest(&checksum.value)
}

/// Missing capability flags are uncollected evidence, not explicit denials.
pub(crate) fn capabilities(value: Option<&GoogleFileCapabilities>) -> Evidence<RemoteCapabilities> {
    let Some(c) = value else {
        return Evidence::NotCollected;
    };
    let flag = |value: Option<bool>| value.map(Evidence::Known).unwrap_or(Evidence::NotCollected);
    Evidence::Known(RemoteCapabilities {
        can_download: flag(c.can_download),
        can_modify_content: flag(c.can_edit),
        can_rename: flag(c.can_rename),
        can_move_item_within_drive: flag(c.can_move_item_within_drive),
        can_trash: flag(c.can_trash),
    })
}

pub(crate) fn kind(mime: &str) -> RemoteKind {
    match mime {
        "application/vnd.google-apps.folder" => RemoteKind::Directory,
        "application/vnd.google-apps.shortcut" => RemoteKind::RemoteShortcut,
        "application/vnd.google-apps.document"
        | "application/vnd.google-apps.spreadsheet"
        | "application/vnd.google-apps.presentation"
        | "application/vnd.google-apps.drawing"
        | "application/vnd.google-apps.form" => RemoteKind::Workspace,
        m if m.starts_with("application/vnd.google-apps.") => RemoteKind::Unsupported,
        _ => RemoteKind::Binary,
    }
}

/// Streaming SHA-256 replica evidence, independent of provider transport checksums.
pub(crate) struct ContentDigest(sha2::Sha256);

impl ContentDigest {
    pub(crate) fn start() -> Self {
        use sha2::Digest;
        Self(sha2::Sha256::new())
    }

    pub(crate) fn update(&mut self, bytes: &[u8]) {
        use sha2::Digest;
        self.0.update(bytes);
    }

    pub(crate) fn finish(self) -> Checksum {
        use sha2::Digest;
        Checksum {
            algorithm: "sha256".into(),
            value: format!("{:x}", self.0.finalize()),
        }
    }
}
