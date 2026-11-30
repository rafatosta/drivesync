use super::*;

/// Google AppId identifier.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AppId(pub String);

/// Typed contract for About.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleAbout {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<GoogleUser>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub storage_quota: Option<GoogleStorageQuota>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub import_formats: Option<std::collections::BTreeMap<String, Vec<String>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub export_formats: Option<std::collections::BTreeMap<String, Vec<String>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_import_sizes: Option<std::collections::BTreeMap<String, String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_installed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder_color_palette: Option<Vec<String>>,
}

/// Typed contract for StorageQuota.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleStorageQuota {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage_in_drive: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage_in_drive_trash: Option<String>,
}

/// Typed contract for App.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleApp {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<AppId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub object_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub product_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub create_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open_url_template: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supports_create: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supports_import: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub installed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authorized: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub use_by_default: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub primary_mime_types: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secondary_mime_types: Option<Vec<String>>,
}

/// Typed contract for AppList.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleAppList {
    #[serde(default)]
    pub items: Vec<GoogleApp>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_page_token: Option<String>,
}

/// Typed contract for AboutOptions.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AboutOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fields: Option<FieldMask>,
}

/// Typed contract for AppListOptions.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AppListOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_filter_extensions: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_filter_mime_types: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fields: Option<FieldMask>,
}

/// Public technical contract for About.
pub trait GoogleAboutApi {
    /// See [`GoogleDriveClient::about_get`] for protocol behavior and errors.
    fn about_get(
        &self,
        session: &GoogleSession,
        options: AboutOptions,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleAbout>> + Send;
}
impl GoogleAboutApi for GoogleDriveClient {
    async fn about_get(
        &self,
        session: &GoogleSession,
        options: AboutOptions,
    ) -> GoogleResult<GoogleAbout> {
        GoogleDriveClient::about_get(self, session, options).await
    }
}

/// Public technical contract for Apps.
pub trait GoogleAppsApi {
    /// See [`GoogleDriveClient::apps_get`] for protocol behavior and errors.
    fn apps_get(
        &self,
        session: &GoogleSession,
        app_id: &AppId,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleApp>> + Send;
    /// See [`GoogleDriveClient::apps_list`] for protocol behavior and errors.
    fn apps_list(
        &self,
        session: &GoogleSession,
        options: AppListOptions,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleAppList>> + Send;
}
impl GoogleAppsApi for GoogleDriveClient {
    async fn apps_get(&self, session: &GoogleSession, app_id: &AppId) -> GoogleResult<GoogleApp> {
        GoogleDriveClient::apps_get(self, session, app_id).await
    }
    async fn apps_list(
        &self,
        session: &GoogleSession,
        options: AppListOptions,
    ) -> GoogleResult<GoogleAppList> {
        GoogleDriveClient::apps_list(self, session, options).await
    }
}
