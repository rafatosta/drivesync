//! Shared functional health and linked-account presentation data.
/// Functional health, independent of the current operational activity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui::dashboard) enum SyncHealth {
    Healthy,
    Pending,
    NeedsAttention,
    #[allow(
        dead_code,
        reason = "The public Engine view has no historical first-sync evidence"
    )]
    InitialSync,
}

impl SyncHealth {
    pub(in crate::ui::dashboard) fn presentation(
        self,
    ) -> (&'static str, &'static str, &'static str, &'static str, bool) {
        match self {
            Self::Healthy => (
                "Everything is in order",
                "Synchronization is working normally.",
                "object-select-symbolic",
                "success",
                false,
            ),
            Self::Pending => (
                "Synchronization issues",
                "There are issues that need to be resolved.",
                "dialog-warning-symbolic",
                "warning",
                true,
            ),
            Self::NeedsAttention => (
                "Attention required",
                "Synchronization could not be confirmed.",
                "dialog-warning-symbolic",
                "warning",
                true,
            ),
            Self::InitialSync => (
                "First synchronization",
                "Preparing and synchronizing your files for the first time.",
                "view-refresh-symbolic",
                "",
                false,
            ),
        }
    }
}

/// Remote usage only; a missing total does not imply unlimited capacity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::ui::dashboard) struct StorageUsageData {
    pub(in crate::ui::dashboard) used_bytes: u64,
    pub(in crate::ui::dashboard) total_bytes: Option<u64>,
}

/// Presentation snapshot for a single linked account, keyed by stable ID.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::ui::dashboard) struct AccountHealthData {
    pub(in crate::ui::dashboard) id: String,
    pub(in crate::ui::dashboard) display_name: String,
    pub(in crate::ui::dashboard) provider_name: String,
    pub(in crate::ui::dashboard) provider_icon_svg: Option<String>,
    pub(in crate::ui::dashboard) health: SyncHealth,
    pub(in crate::ui::dashboard) storage: Option<StorageUsageData>,
}
