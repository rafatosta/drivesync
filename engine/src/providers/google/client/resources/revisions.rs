use super::*;

/// Typed contract for Revision.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleRevision {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<RevisionId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mime_type: Option<MimeType>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modified_time: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_forever: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub md5_checksum: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub published: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub publish_auto: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub published_outside_domain: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original_filename: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_modifying_user: Option<GoogleUser>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub export_links: Option<std::collections::BTreeMap<String, String>>,
}

/// Typed contract for RevisionWrite.
#[derive(Clone, Default, Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleRevisionWrite {
    #[serde(skip_serializing_if = "GooglePatch::is_unchanged")]
    pub keep_forever: GooglePatch<bool>,
    #[serde(skip_serializing_if = "GooglePatch::is_unchanged")]
    pub published: GooglePatch<bool>,
    #[serde(skip_serializing_if = "GooglePatch::is_unchanged")]
    pub publish_auto: GooglePatch<bool>,
    #[serde(skip_serializing_if = "GooglePatch::is_unchanged")]
    pub published_outside_domain: GooglePatch<bool>,
}

/// Typed contract for RevisionList.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleRevisionList {
    #[serde(default)]
    pub revisions: Vec<GoogleRevision>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_page_token: Option<String>,
}

/// Typed contract for RevisionGetOptions.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RevisionGetOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fields: Option<FieldMask>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub acknowledge_abuse: Option<bool>,
}

/// Typed contract for RevisionListOptions.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RevisionListOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fields: Option<FieldMask>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_size: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_token: Option<String>,
}

/// Public technical contract for Revisions.
pub trait GoogleRevisionsApi {
    /// See [`GoogleDriveClient::revisions_delete`] for protocol behavior and errors.
    fn revisions_delete(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        revision_id: &RevisionId,
    ) -> impl std::future::Future<Output = GoogleResult<()>> + Send;
    /// See [`GoogleDriveClient::revisions_get`] for protocol behavior and errors.
    fn revisions_get(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        revision_id: &RevisionId,
        options: RevisionGetOptions,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleRevision>> + Send;
    /// See [`GoogleDriveClient::revisions_list`] for protocol behavior and errors.
    fn revisions_list(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        options: RevisionListOptions,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleRevisionList>> + Send;
    /// See [`GoogleDriveClient::revisions_update`] for protocol behavior and errors.
    fn revisions_update(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        revision_id: &RevisionId,
        request: GoogleRevisionWrite,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleRevision>> + Send;
}
impl GoogleRevisionsApi for GoogleDriveClient {
    async fn revisions_delete(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        revision_id: &RevisionId,
    ) -> GoogleResult<()> {
        GoogleDriveClient::revisions_delete(self, session, file_id, revision_id).await
    }
    async fn revisions_get(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        revision_id: &RevisionId,
        options: RevisionGetOptions,
    ) -> GoogleResult<GoogleRevision> {
        GoogleDriveClient::revisions_get(self, session, file_id, revision_id, options).await
    }
    async fn revisions_list(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        options: RevisionListOptions,
    ) -> GoogleResult<GoogleRevisionList> {
        GoogleDriveClient::revisions_list(self, session, file_id, options).await
    }
    async fn revisions_update(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        revision_id: &RevisionId,
        request: GoogleRevisionWrite,
    ) -> GoogleResult<GoogleRevision> {
        GoogleDriveClient::revisions_update(self, session, file_id, revision_id, request).await
    }
}
