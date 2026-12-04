//! Values exchanged with the caller; identifiers are opaque to presentation.
/// Provider-assigned identifier, never parsed by the picker.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct RemoteFolderId(pub(crate) String);
/// A folder and its optional immediate parent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RemoteFolder {
    pub(crate) id: RemoteFolderId,
    pub(crate) name: String,
    pub(crate) parent_id: Option<RemoteFolderId>,
}
/// Known path ordered from the configured root through the selected folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RemoteFolderLocation {
    pub(crate) folder: RemoteFolder,
    pub(crate) path: Vec<RemoteFolder>,
}
/// Caller-supplied identity and eligible navigation root.
#[derive(Debug, Clone)]
pub(crate) struct RemoteFolderPickerConfig {
    pub(crate) provider_name: String,
    /// SVG source supplied by the caller, rather than a theme icon name.
    pub(crate) provider_icon_svg: String,
    pub(crate) account_label: String,
    pub(crate) root: RemoteFolder,
}
/// Terminal response; emitted once per picker instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RemoteFolderPickerResult {
    Selected(RemoteFolderLocation),
    Cancelled,
}
