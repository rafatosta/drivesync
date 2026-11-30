use super::*;

/// Typed contract for FileList.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleFileList {
    #[serde(default)]
    pub files: Vec<GoogleFile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_page_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub incomplete_search: Option<bool>,
}

/// Typed contract for CseToken.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoogleCseToken {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_id: Option<FileId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_kacls_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_kacls_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub jwt: Option<String>,
}
impl std::fmt::Debug for GoogleCseToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GoogleCseToken").finish_non_exhaustive()
    }
}

/// Typed contract for GeneratedIds.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleGeneratedIds {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ids: Option<Vec<FileId>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub space: Option<String>,
}

/// Typed contract for ModifyLabelsResponse.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleModifyLabelsResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modified_labels: Option<Vec<GoogleLabel>>,
}

/// Typed contract for FileWrite.
#[derive(Clone, Default, Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleFileWrite {
    /// Optional pre-generated identity for creation only, never a new update target.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<FileId>,
    #[serde(skip_serializing_if = "GooglePatch::is_unchanged")]
    pub name: GooglePatch<String>,
    #[serde(skip_serializing_if = "GooglePatch::is_unchanged")]
    pub mime_type: GooglePatch<MimeType>,
    #[serde(skip_serializing_if = "GooglePatch::is_unchanged")]
    pub description: GooglePatch<String>,
    #[serde(skip_serializing_if = "GooglePatch::is_unchanged")]
    pub trashed: GooglePatch<bool>,
    #[serde(skip_serializing_if = "GooglePatch::is_unchanged")]
    pub parents: GooglePatch<Vec<FileId>>,
    #[serde(skip_serializing_if = "GooglePatch::is_unchanged")]
    pub starred: GooglePatch<bool>,
    #[serde(skip_serializing_if = "GooglePatch::is_unchanged")]
    pub properties: GooglePatch<std::collections::BTreeMap<String, String>>,
    #[serde(skip_serializing_if = "GooglePatch::is_unchanged")]
    pub app_properties: GooglePatch<std::collections::BTreeMap<String, String>>,
    #[serde(skip_serializing_if = "GooglePatch::is_unchanged")]
    pub copy_requires_writer_permission: GooglePatch<bool>,
    #[serde(skip_serializing_if = "GooglePatch::is_unchanged")]
    pub folder_color_rgb: GooglePatch<String>,
    #[serde(skip_serializing_if = "GooglePatch::is_unchanged")]
    pub modified_time: GooglePatch<String>,
}

/// Typed contract for LabelList.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleLabelList {
    #[serde(default)]
    pub labels: Vec<GoogleLabel>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_page_token: Option<String>,
}

/// Typed contract for CseTokenOptions.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct CseTokenOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_id: Option<FileId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<FileId>,
}

/// Typed contract for EmptyTrashOptions.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct EmptyTrashOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drive_id: Option<DriveId>,
}

/// Typed contract for FileCopyOptions.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct FileCopyOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supports_all_drives: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ignore_default_visibility: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fields: Option<FieldMask>,
}

/// Typed contract for FileCreateOptions.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct FileCreateOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supports_all_drives: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ignore_default_visibility: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub use_content_as_indexable_text: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_revision_forever: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fields: Option<FieldMask>,
}

/// Typed contract for FileDeleteOptions.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct FileDeleteOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supports_all_drives: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enforce_single_parent: Option<bool>,
}

/// Typed contract for FileDownloadOptions.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct FileDownloadOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mime_type: Option<MimeType>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision_id: Option<RevisionId>,
}

/// Typed contract for FileListOptions.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct FileListOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub q: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corpora: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drive_id: Option<DriveId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_size: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spaces: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order_by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fields: Option<FieldMask>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub include_items_from_all_drives: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supports_all_drives: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub include_permissions_for_view: Option<String>,
}

/// Typed contract for FileUpdateOptions.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct FileUpdateOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub add_parents: Option<Vec<FileId>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remove_parents: Option<Vec<FileId>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supports_all_drives: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_revision_forever: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub use_content_as_indexable_text: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fields: Option<FieldMask>,
}

/// Typed contract for FileWatchOptions.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct FileWatchOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub acknowledge_abuse: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supports_all_drives: Option<bool>,
}

/// Typed contract for GenerateIdsOptions.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GenerateIdsOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub space: Option<String>,
    #[serde(rename = "type")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub type_: Option<String>,
}

/// Typed contract for LabelListOptions.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct LabelListOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_size: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_token: Option<String>,
}

/// Typed contract for ModifyLabelsRequest.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleModifyLabelsRequest {
    #[serde(default)]
    pub label_modifications: Vec<GoogleLabelModification>,
}

/// Typed contract for LabelModification.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleLabelModification {
    pub label_id: String,
    #[serde(default)]
    pub field_modifications: Vec<GoogleLabelFieldModification>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remove_label: Option<bool>,
}

/// Typed contract for LabelFieldModification.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleLabelFieldModification {
    pub field_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub set_text_values: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub set_integer_values: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub set_date_values: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub set_selection_values: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unset_values: Option<bool>,
}

impl GoogleFileWrite {
    /// Updating parents in the JSON body can be ignored remotely. Require the
    /// official addParents/removeParents query mechanism instead.
    pub(in crate::providers::google::client) fn validate_update(&self) -> GoogleResult<()> {
        if self.id.is_some() || !matches!(self.parents, GooglePatch::Unchanged) {
            return Err(transport::invalid_argument());
        }
        Ok(())
    }
}

/// Public technical contract for Files.
pub trait GoogleFilesApi {
    /// See [`GoogleDriveClient::files_copy`] for protocol behavior and errors.
    fn files_copy(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        request: GoogleFileWrite,
        options: FileCopyOptions,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleFile>> + Send;
    /// See [`GoogleDriveClient::files_create`] for protocol behavior and errors.
    fn files_create(
        &self,
        session: &GoogleSession,
        request: GoogleFileWrite,
        options: FileCreateOptions,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleFile>> + Send;
    /// See [`GoogleDriveClient::files_delete`] for protocol behavior and errors.
    fn files_delete(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        options: FileDeleteOptions,
    ) -> impl std::future::Future<Output = GoogleResult<()>> + Send;
    /// See [`GoogleDriveClient::files_download`] for protocol behavior and errors.
    fn files_download(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        options: FileDownloadOptions,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleOperation>> + Send;
    /// See [`GoogleDriveClient::files_empty_trash`] for protocol behavior and errors.
    fn files_empty_trash(
        &self,
        session: &GoogleSession,
        options: EmptyTrashOptions,
    ) -> impl std::future::Future<Output = GoogleResult<()>> + Send;
    /// See [`GoogleDriveClient::files_export`] for protocol behavior and errors.
    fn files_export(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        mime_type: &MimeType,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleByteStream>> + Send;
    /// See [`GoogleDriveClient::files_generate_cse_token`] for protocol behavior and errors.
    fn files_generate_cse_token(
        &self,
        session: &GoogleSession,
        options: CseTokenOptions,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleCseToken>> + Send;
    /// See [`GoogleDriveClient::files_generate_ids`] for protocol behavior and errors.
    fn files_generate_ids(
        &self,
        session: &GoogleSession,
        options: GenerateIdsOptions,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleGeneratedIds>> + Send;
    /// See [`GoogleDriveClient::files_get`] for protocol behavior and errors.
    fn files_get(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        options: FileGetOptions,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleFile>> + Send;
    /// See [`GoogleDriveClient::files_list`] for protocol behavior and errors.
    fn files_list(
        &self,
        session: &GoogleSession,
        options: FileListOptions,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleFileList>> + Send;
    /// See [`GoogleDriveClient::files_list_labels`] for protocol behavior and errors.
    fn files_list_labels(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        options: LabelListOptions,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleLabelList>> + Send;
    /// See [`GoogleDriveClient::files_modify_labels`] for protocol behavior and errors.
    fn files_modify_labels(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        request: GoogleModifyLabelsRequest,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleModifyLabelsResponse>> + Send;
    /// See [`GoogleDriveClient::files_update`] for protocol behavior and errors.
    fn files_update(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        request: GoogleFileWrite,
        options: FileUpdateOptions,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleFile>> + Send;
    /// See [`GoogleDriveClient::files_watch`] for protocol behavior and errors.
    fn files_watch(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        options: FileWatchOptions,
        channel: GoogleChannelRequest,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleChannel>> + Send;
}
impl GoogleFilesApi for GoogleDriveClient {
    async fn files_copy(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        request: GoogleFileWrite,
        options: FileCopyOptions,
    ) -> GoogleResult<GoogleFile> {
        GoogleDriveClient::files_copy(self, session, file_id, request, options).await
    }
    async fn files_create(
        &self,
        session: &GoogleSession,
        request: GoogleFileWrite,
        options: FileCreateOptions,
    ) -> GoogleResult<GoogleFile> {
        GoogleDriveClient::files_create(self, session, request, options).await
    }
    async fn files_delete(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        options: FileDeleteOptions,
    ) -> GoogleResult<()> {
        GoogleDriveClient::files_delete(self, session, file_id, options).await
    }
    async fn files_download(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        options: FileDownloadOptions,
    ) -> GoogleResult<GoogleOperation> {
        GoogleDriveClient::files_download(self, session, file_id, options).await
    }
    async fn files_empty_trash(
        &self,
        session: &GoogleSession,
        options: EmptyTrashOptions,
    ) -> GoogleResult<()> {
        GoogleDriveClient::files_empty_trash(self, session, options).await
    }
    async fn files_export(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        mime_type: &MimeType,
    ) -> GoogleResult<GoogleByteStream> {
        GoogleDriveClient::files_export(self, session, file_id, mime_type).await
    }
    async fn files_generate_cse_token(
        &self,
        session: &GoogleSession,
        options: CseTokenOptions,
    ) -> GoogleResult<GoogleCseToken> {
        GoogleDriveClient::files_generate_cse_token(self, session, options).await
    }
    async fn files_generate_ids(
        &self,
        session: &GoogleSession,
        options: GenerateIdsOptions,
    ) -> GoogleResult<GoogleGeneratedIds> {
        GoogleDriveClient::files_generate_ids(self, session, options).await
    }
    async fn files_get(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        options: FileGetOptions,
    ) -> GoogleResult<GoogleFile> {
        GoogleDriveClient::files_get(self, session, file_id, options).await
    }
    async fn files_list(
        &self,
        session: &GoogleSession,
        options: FileListOptions,
    ) -> GoogleResult<GoogleFileList> {
        GoogleDriveClient::files_list(self, session, options).await
    }
    async fn files_list_labels(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        options: LabelListOptions,
    ) -> GoogleResult<GoogleLabelList> {
        GoogleDriveClient::files_list_labels(self, session, file_id, options).await
    }
    async fn files_modify_labels(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        request: GoogleModifyLabelsRequest,
    ) -> GoogleResult<GoogleModifyLabelsResponse> {
        GoogleDriveClient::files_modify_labels(self, session, file_id, request).await
    }
    async fn files_update(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        request: GoogleFileWrite,
        options: FileUpdateOptions,
    ) -> GoogleResult<GoogleFile> {
        GoogleDriveClient::files_update(self, session, file_id, request, options).await
    }
    async fn files_watch(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        options: FileWatchOptions,
        channel: GoogleChannelRequest,
    ) -> GoogleResult<GoogleChannel> {
        GoogleDriveClient::files_watch(self, session, file_id, options, channel).await
    }
}
