use super::*;

/// Typed contract for Drive.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleDrive {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<DriveId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hidden: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_time: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restrictions: Option<GoogleDriveRestrictions>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<GoogleDriveCapabilities>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color_rgb: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background_image_link: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub org_unit_id: Option<String>,
}

/// Typed contract for DriveRestrictions.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleDriveRestrictions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub copy_requires_writer_permission: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub domain_users_only: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drive_members_only: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub admin_managed_restrictions: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sharing_folders_requires_organizer_permission: Option<bool>,
}

/// Typed contract for DriveCapabilities.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleDriveCapabilities {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub can_add_children: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub can_comment: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub can_copy: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub can_delete_drive: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub can_download: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub can_edit: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub can_list_children: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub can_manage_members: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub can_read_revisions: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub can_rename: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub can_share: Option<bool>,
}

/// Typed contract for DriveWrite.
#[derive(Clone, Default, Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleDriveWrite {
    #[serde(skip_serializing_if = "GooglePatch::is_unchanged")]
    pub name: GooglePatch<String>,
    #[serde(skip_serializing_if = "GooglePatch::is_unchanged")]
    pub restrictions: GooglePatch<GoogleDriveRestrictions>,
    #[serde(skip_serializing_if = "GooglePatch::is_unchanged")]
    pub color_rgb: GooglePatch<String>,
}

/// Typed contract for DriveList.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleDriveList {
    #[serde(default)]
    pub drives: Vec<GoogleDrive>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_page_token: Option<String>,
}

/// Typed contract for DriveDeleteOptions.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DriveDeleteOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_item_deletion: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub use_domain_admin_access: Option<bool>,
}

/// Typed contract for DriveGetOptions.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DriveGetOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub use_domain_admin_access: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fields: Option<FieldMask>,
}

/// Typed contract for DriveListOptions.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DriveListOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_size: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub q: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub use_domain_admin_access: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fields: Option<FieldMask>,
}

/// Typed contract for DriveUpdateOptions.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DriveUpdateOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub use_domain_admin_access: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fields: Option<FieldMask>,
}

/// Public technical contract for Drives.
pub trait GoogleDrivesApi {
    /// See [`GoogleDriveClient::drives_create`] for protocol behavior and errors.
    fn drives_create(
        &self,
        session: &GoogleSession,
        request_id: &RequestId,
        request: GoogleDriveWrite,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleDrive>> + Send;
    /// See [`GoogleDriveClient::drives_delete`] for protocol behavior and errors.
    fn drives_delete(
        &self,
        session: &GoogleSession,
        drive_id: &DriveId,
        options: DriveDeleteOptions,
    ) -> impl std::future::Future<Output = GoogleResult<()>> + Send;
    /// See [`GoogleDriveClient::drives_get`] for protocol behavior and errors.
    fn drives_get(
        &self,
        session: &GoogleSession,
        drive_id: &DriveId,
        options: DriveGetOptions,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleDrive>> + Send;
    /// See [`GoogleDriveClient::drives_hide`] for protocol behavior and errors.
    fn drives_hide(
        &self,
        session: &GoogleSession,
        drive_id: &DriveId,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleDrive>> + Send;
    /// See [`GoogleDriveClient::drives_list`] for protocol behavior and errors.
    fn drives_list(
        &self,
        session: &GoogleSession,
        options: DriveListOptions,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleDriveList>> + Send;
    /// See [`GoogleDriveClient::drives_unhide`] for protocol behavior and errors.
    fn drives_unhide(
        &self,
        session: &GoogleSession,
        drive_id: &DriveId,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleDrive>> + Send;
    /// See [`GoogleDriveClient::drives_update`] for protocol behavior and errors.
    fn drives_update(
        &self,
        session: &GoogleSession,
        drive_id: &DriveId,
        request: GoogleDriveWrite,
        options: DriveUpdateOptions,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleDrive>> + Send;
}
impl GoogleDrivesApi for GoogleDriveClient {
    async fn drives_create(
        &self,
        session: &GoogleSession,
        request_id: &RequestId,
        request: GoogleDriveWrite,
    ) -> GoogleResult<GoogleDrive> {
        GoogleDriveClient::drives_create(self, session, request_id, request).await
    }
    async fn drives_delete(
        &self,
        session: &GoogleSession,
        drive_id: &DriveId,
        options: DriveDeleteOptions,
    ) -> GoogleResult<()> {
        GoogleDriveClient::drives_delete(self, session, drive_id, options).await
    }
    async fn drives_get(
        &self,
        session: &GoogleSession,
        drive_id: &DriveId,
        options: DriveGetOptions,
    ) -> GoogleResult<GoogleDrive> {
        GoogleDriveClient::drives_get(self, session, drive_id, options).await
    }
    async fn drives_hide(
        &self,
        session: &GoogleSession,
        drive_id: &DriveId,
    ) -> GoogleResult<GoogleDrive> {
        GoogleDriveClient::drives_hide(self, session, drive_id).await
    }
    async fn drives_list(
        &self,
        session: &GoogleSession,
        options: DriveListOptions,
    ) -> GoogleResult<GoogleDriveList> {
        GoogleDriveClient::drives_list(self, session, options).await
    }
    async fn drives_unhide(
        &self,
        session: &GoogleSession,
        drive_id: &DriveId,
    ) -> GoogleResult<GoogleDrive> {
        GoogleDriveClient::drives_unhide(self, session, drive_id).await
    }
    async fn drives_update(
        &self,
        session: &GoogleSession,
        drive_id: &DriveId,
        request: GoogleDriveWrite,
        options: DriveUpdateOptions,
    ) -> GoogleResult<GoogleDrive> {
        GoogleDriveClient::drives_update(self, session, drive_id, request, options).await
    }
}
