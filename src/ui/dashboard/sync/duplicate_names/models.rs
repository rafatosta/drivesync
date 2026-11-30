//! Presentation contract. Name allocation, validation and effects belong to the future backend.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DuplicateFile {
    pub id: String,
    pub name: String,
    pub size: Option<u64>,
    pub modified_millis: Option<i64>,
}
#[derive(Clone, Debug)]
pub struct DuplicateOccurrence {
    pub id: String,
    pub name: String,
    pub folder: Option<String>,
    /// Published affected items; not necessarily the complete set of remote siblings.
    pub files: Vec<DuplicateFile>,
    pub complete: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RenameMode {
    Automatic,
    Custom(String),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenameRequest {
    pub occurrence_id: String,
    pub file_id: String,
    pub mode: RenameMode,
}
#[derive(Clone, Debug)]
pub struct RenamePreview {
    /// Echoed request prevents an older asynchronous preview replacing the current selection.
    pub request: RenameRequest,
    pub names: Vec<(String, String)>,
}
#[derive(Clone, Debug)]
pub enum RenameState {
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
