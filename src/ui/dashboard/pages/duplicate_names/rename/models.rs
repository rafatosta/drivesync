//! Presentation contract. Name allocation, validation and effects belong to the future backend.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::ui::dashboard) struct DuplicateFile {
    pub(in crate::ui::dashboard) id: String,
    pub(in crate::ui::dashboard) name: String,
    pub(in crate::ui::dashboard) size: Option<u64>,
    pub(in crate::ui::dashboard) modified_millis: Option<i64>,
}
#[derive(Clone, Debug)]
pub(in crate::ui::dashboard) struct DuplicateOccurrence {
    pub(in crate::ui::dashboard) id: String,
    pub(in crate::ui::dashboard) name: String,
    pub(in crate::ui::dashboard) folder: Option<String>,
    /// Published affected items; not necessarily the complete set of remote siblings.
    pub(in crate::ui::dashboard) files: Vec<DuplicateFile>,
    pub(in crate::ui::dashboard) complete: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::ui::dashboard) enum RenameMode {
    Automatic,
    Custom(String),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::ui::dashboard) struct RenameRequest {
    pub(in crate::ui::dashboard) occurrence_id: String,
    pub(in crate::ui::dashboard) file_id: String,
    pub(in crate::ui::dashboard) mode: RenameMode,
}
#[derive(Clone, Debug)]
pub(in crate::ui::dashboard) struct RenamePreview {
    /// Echoed request prevents an older asynchronous preview replacing the current selection.
    pub(in crate::ui::dashboard) request: RenameRequest,
    pub(in crate::ui::dashboard) names: Vec<(String, String)>,
}
#[derive(Clone, Debug)]
pub(in crate::ui::dashboard) enum RenameState {
    #[expect(dead_code, reason = "Reserved for the duplicate-name backend")]
    Editing,
    Running,
    Failed(String),
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "Reserved for the duplicate-name backend")
    )]
    Succeeded,
}
