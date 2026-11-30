use super::*;

/// Typed contract for PermissionWrite.
#[derive(Clone, Default, Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GooglePermissionWrite {
    #[serde(rename = "type")]
    #[serde(skip_serializing_if = "GooglePatch::is_unchanged")]
    pub type_: GooglePatch<String>,
    #[serde(skip_serializing_if = "GooglePatch::is_unchanged")]
    pub role: GooglePatch<String>,
    #[serde(skip_serializing_if = "GooglePatch::is_unchanged")]
    pub email_address: GooglePatch<String>,
    #[serde(skip_serializing_if = "GooglePatch::is_unchanged")]
    pub domain: GooglePatch<String>,
    #[serde(skip_serializing_if = "GooglePatch::is_unchanged")]
    pub allow_file_discovery: GooglePatch<bool>,
    #[serde(skip_serializing_if = "GooglePatch::is_unchanged")]
    pub expiration_time: GooglePatch<String>,
    #[serde(skip_serializing_if = "GooglePatch::is_unchanged")]
    pub view: GooglePatch<String>,
}

/// Typed contract for PermissionList.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GooglePermissionList {
    #[serde(default)]
    pub permissions: Vec<GooglePermission>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_page_token: Option<String>,
}

/// Typed contract for PermissionCreateOptions.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PermissionCreateOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub send_notification_email: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email_message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supports_all_drives: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transfer_ownership: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub use_domain_admin_access: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fields: Option<FieldMask>,
}

/// Typed contract for PermissionDeleteOptions.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PermissionDeleteOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supports_all_drives: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub use_domain_admin_access: Option<bool>,
}

/// Typed contract for PermissionGetOptions.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PermissionGetOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supports_all_drives: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub use_domain_admin_access: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fields: Option<FieldMask>,
}

/// Typed contract for PermissionListOptions.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PermissionListOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supports_all_drives: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub use_domain_admin_access: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_size: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fields: Option<FieldMask>,
}

/// Typed contract for PermissionUpdateOptions.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PermissionUpdateOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supports_all_drives: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub use_domain_admin_access: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remove_expiration: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transfer_ownership: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fields: Option<FieldMask>,
}

/// Public technical contract for Permissions.
pub trait GooglePermissionsApi {
    /// See [`GoogleDriveClient::permissions_create`] for protocol behavior and errors.
    fn permissions_create(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        request: GooglePermissionWrite,
        options: PermissionCreateOptions,
    ) -> impl std::future::Future<Output = GoogleResult<GooglePermission>> + Send;
    /// See [`GoogleDriveClient::permissions_delete`] for protocol behavior and errors.
    fn permissions_delete(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        permission_id: &PermissionId,
        options: PermissionDeleteOptions,
    ) -> impl std::future::Future<Output = GoogleResult<()>> + Send;
    /// See [`GoogleDriveClient::permissions_get`] for protocol behavior and errors.
    fn permissions_get(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        permission_id: &PermissionId,
        options: PermissionGetOptions,
    ) -> impl std::future::Future<Output = GoogleResult<GooglePermission>> + Send;
    /// See [`GoogleDriveClient::permissions_list`] for protocol behavior and errors.
    fn permissions_list(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        options: PermissionListOptions,
    ) -> impl std::future::Future<Output = GoogleResult<GooglePermissionList>> + Send;
    /// See [`GoogleDriveClient::permissions_update`] for protocol behavior and errors.
    fn permissions_update(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        permission_id: &PermissionId,
        request: GooglePermissionWrite,
        options: PermissionUpdateOptions,
    ) -> impl std::future::Future<Output = GoogleResult<GooglePermission>> + Send;
}
impl GooglePermissionsApi for GoogleDriveClient {
    async fn permissions_create(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        request: GooglePermissionWrite,
        options: PermissionCreateOptions,
    ) -> GoogleResult<GooglePermission> {
        GoogleDriveClient::permissions_create(self, session, file_id, request, options).await
    }
    async fn permissions_delete(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        permission_id: &PermissionId,
        options: PermissionDeleteOptions,
    ) -> GoogleResult<()> {
        GoogleDriveClient::permissions_delete(self, session, file_id, permission_id, options).await
    }
    async fn permissions_get(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        permission_id: &PermissionId,
        options: PermissionGetOptions,
    ) -> GoogleResult<GooglePermission> {
        GoogleDriveClient::permissions_get(self, session, file_id, permission_id, options).await
    }
    async fn permissions_list(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        options: PermissionListOptions,
    ) -> GoogleResult<GooglePermissionList> {
        GoogleDriveClient::permissions_list(self, session, file_id, options).await
    }
    async fn permissions_update(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        permission_id: &PermissionId,
        request: GooglePermissionWrite,
        options: PermissionUpdateOptions,
    ) -> GoogleResult<GooglePermission> {
        GoogleDriveClient::permissions_update(
            self,
            session,
            file_id,
            permission_id,
            request,
            options,
        )
        .await
    }
}
