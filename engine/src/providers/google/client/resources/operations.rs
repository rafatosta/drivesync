use super::*;

/// Google OperationName identifier.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct OperationName(pub String);

/// Typed contract for Operation.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoogleOperation {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<OperationName>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub done: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<GoogleOperationMetadata>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub response: Option<GoogleDownloadFileResponse>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<GoogleRpcStatus>,
}
impl std::fmt::Debug for GoogleOperation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GoogleOperation").finish_non_exhaustive()
    }
}

/// Typed contract for OperationMetadata.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleOperationMetadata {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress_percent: Option<i32>,
}

/// Typed contract for RpcStatus.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoogleRpcStatus {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<Vec<GoogleRpcDetail>>,
}
impl std::fmt::Debug for GoogleRpcStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GoogleRpcStatus").finish_non_exhaustive()
    }
}

/// Typed contract for RpcDetail.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoogleRpcDetail {
    #[serde(rename = "@type")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub type_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<std::collections::BTreeMap<String, String>>,
}
impl std::fmt::Debug for GoogleRpcDetail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GoogleRpcDetail").finish_non_exhaustive()
    }
}

/// Typed contract for DownloadFileResponse.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoogleDownloadFileResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download_uri: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub partial_download_allowed: Option<bool>,
}
impl std::fmt::Debug for GoogleDownloadFileResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GoogleDownloadFileResponse")
            .finish_non_exhaustive()
    }
}

/// Public technical contract for Operations.
pub trait GoogleOperationsApi {
    /// See [`GoogleDriveClient::operations_get`] for protocol behavior and errors.
    fn operations_get(
        &self,
        session: &GoogleSession,
        name: &OperationName,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleOperation>> + Send;
}
impl GoogleOperationsApi for GoogleDriveClient {
    async fn operations_get(
        &self,
        session: &GoogleSession,
        name: &OperationName,
    ) -> GoogleResult<GoogleOperation> {
        GoogleDriveClient::operations_get(self, session, name).await
    }
}
