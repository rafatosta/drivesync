use super::*;

/// Typed contract for StartPageToken.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleStartPageToken {
    pub start_page_token: String,
}

/// Google ChannelId identifier.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ChannelId(pub String);

/// Typed contract for Change.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleChange {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_id: Option<FileId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<GoogleFile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub removed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drive_id: Option<DriveId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drive: Option<GoogleDrive>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change_id: Option<String>,
}

/// Typed contract for ChangeList.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleChangeList {
    #[serde(default)]
    pub changes: Vec<GoogleChange>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_page_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new_start_page_token: Option<String>,
}

/// Typed contract for Channel.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoogleChannel {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<ChannelId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resource_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resource_uri: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expiration: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    #[serde(rename = "type")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub type_: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub params: Option<std::collections::BTreeMap<String, String>>,
}
impl std::fmt::Debug for GoogleChannel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GoogleChannel").finish_non_exhaustive()
    }
}

/// Typed contract for ChangeScopeOptions.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ChangeScopeOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drive_id: Option<DriveId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supports_all_drives: Option<bool>,
}

/// Typed contract for ChangeListOptions.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ChangeListOptions {
    pub page_token: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drive_id: Option<DriveId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_size: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spaces: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub include_removed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub include_corpus_removals: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub include_items_from_all_drives: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supports_all_drives: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fields: Option<FieldMask>,
}

/// Typed contract for ChangeWatchOptions.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ChangeWatchOptions {
    pub page_token: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drive_id: Option<DriveId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_size: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spaces: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub include_removed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub include_items_from_all_drives: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supports_all_drives: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fields: Option<FieldMask>,
}

/// Typed contract for ChannelRequest.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoogleChannelRequest {
    pub id: String,
    #[serde(rename = "type")]
    pub type_: String,
    pub address: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expiration: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub params: Option<std::collections::BTreeMap<String, String>>,
}
impl std::fmt::Debug for GoogleChannelRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GoogleChannelRequest")
            .finish_non_exhaustive()
    }
}

/// Typed contract for ChannelStopRequest.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleChannelStopRequest {
    pub id: ChannelId,
    pub resource_id: String,
}

/// Public technical contract for Changes.
pub trait GoogleChangesApi {
    /// See [`GoogleDriveClient::changes_get_start_page_token`] for protocol behavior and errors.
    fn changes_get_start_page_token(
        &self,
        session: &GoogleSession,
        options: ChangeScopeOptions,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleStartPageToken>> + Send;
    /// See [`GoogleDriveClient::changes_list`] for protocol behavior and errors.
    fn changes_list(
        &self,
        session: &GoogleSession,
        options: ChangeListOptions,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleChangeList>> + Send;
    /// See [`GoogleDriveClient::changes_watch`] for protocol behavior and errors.
    fn changes_watch(
        &self,
        session: &GoogleSession,
        options: ChangeWatchOptions,
        channel: GoogleChannelRequest,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleChannel>> + Send;
}
impl GoogleChangesApi for GoogleDriveClient {
    async fn changes_get_start_page_token(
        &self,
        session: &GoogleSession,
        options: ChangeScopeOptions,
    ) -> GoogleResult<GoogleStartPageToken> {
        GoogleDriveClient::changes_get_start_page_token(self, session, options).await
    }
    async fn changes_list(
        &self,
        session: &GoogleSession,
        options: ChangeListOptions,
    ) -> GoogleResult<GoogleChangeList> {
        GoogleDriveClient::changes_list(self, session, options).await
    }
    async fn changes_watch(
        &self,
        session: &GoogleSession,
        options: ChangeWatchOptions,
        channel: GoogleChannelRequest,
    ) -> GoogleResult<GoogleChannel> {
        GoogleDriveClient::changes_watch(self, session, options, channel).await
    }
}

/// Public technical contract for Channels.
pub trait GoogleChannelsApi {
    /// See [`GoogleDriveClient::channels_stop`] for protocol behavior and errors.
    fn channels_stop(
        &self,
        session: &GoogleSession,
        channel: GoogleChannelStopRequest,
    ) -> impl std::future::Future<Output = GoogleResult<()>> + Send;
}
impl GoogleChannelsApi for GoogleDriveClient {
    async fn channels_stop(
        &self,
        session: &GoogleSession,
        channel: GoogleChannelStopRequest,
    ) -> GoogleResult<()> {
        GoogleDriveClient::channels_stop(self, session, channel).await
    }
}
