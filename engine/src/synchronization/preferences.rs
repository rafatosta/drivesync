//! Account synchronization policy and evidence-bound deletion review contracts.
use crate::models::Path;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SynchronizationDirection {
    #[default]
    Bidirectional,
    DownloadOnly,
    UploadOnly,
}

/// All deletion effects remain recoverable, regardless of these preferences.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SynchronizationPreferences {
    pub direction: SynchronizationDirection,
    pub propagate_deletions: bool,
    pub confirm_deletions: bool,
}
impl Default for SynchronizationPreferences {
    fn default() -> Self {
        Self {
            direction: SynchronizationDirection::Bidirectional,
            propagate_deletions: true,
            confirm_deletions: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeletionTarget {
    Computer,
    Remote,
}

/// Opaque consent ID identifies one current item incarnation and proposed effect.
/// IDs expire on changed evidence, scope replacement, shutdown or restart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeletionRequest {
    pub id: String,
    pub path: Path,
    pub target: DeletionTarget,
    /// Logical name from current provider evidence, without a placeholder suffix.
    pub display_name: String,
    pub is_directory: bool,
}
