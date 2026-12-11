//! Google Drive folder browsing and response validation.
use super::*;
use crate::connection::remote_folders::remote_error;
use crate::{EngineError, EngineResult, RemoteFolder, RemoteFolderErrorKind, RemoteFolderPage};
const FOLDER_MIME: &str = "application/vnd.google-apps.folder";

pub(crate) async fn get(
    client: GoogleDriveClient,
    session: GoogleSession,
    id: String,
) -> EngineResult<RemoteFolder> {
    let file = client
        .files_get(
            &session,
            &FileId(id.clone()),
            FileGetOptions {
                fields: Some(FieldMask("id,name,mimeType,trashed".into())),
                supports_all_drives: Some(true),
                ..Default::default()
            },
        )
        .await
        .map_err(provider_error)?;
    let result = folder(file, None)?;
    if result.id != id {
        return Err(remote_error(RemoteFolderErrorKind::InvalidResponse));
    }
    Ok(result)
}
pub(crate) async fn root(
    client: GoogleDriveClient,
    session: GoogleSession,
) -> EngineResult<RemoteFolder> {
    let file = client
        .files_get(
            &session,
            &FileId("root".into()),
            FileGetOptions {
                fields: Some(FieldMask("id,name,mimeType,trashed".into())),
                ..Default::default()
            },
        )
        .await
        .map_err(provider_error)?;
    folder(file, None)
}
/// Return one validated child-folder page; reject incomplete searches and empty cursors.
pub(crate) async fn list(
    client: GoogleDriveClient,
    session: GoogleSession,
    parent: String,
    page_token: Option<String>,
) -> EngineResult<RemoteFolderPage> {
    let quoted = parent.replace('\\', "\\\\").replace('\'', "\\'");
    let page = client
        .files_list(
            &session,
            FileListOptions {
                q: Some(format!(
                    "'{quoted}' in parents and mimeType = '{FOLDER_MIME}' and trashed = false"
                )),
                spaces: Some("drive".into()),
                corpora: Some("user".into()),
                page_size: Some(100),
                page_token,
                order_by: Some("name".into()),
                fields: Some(FieldMask(
                    "nextPageToken,incompleteSearch,files(id,name,mimeType,parents,trashed)".into(),
                )),
                supports_all_drives: Some(true),
                include_items_from_all_drives: Some(true),
                ..Default::default()
            },
        )
        .await
        .map_err(provider_error)?;
    if page.incomplete_search == Some(true)
        || page
            .next_page_token
            .as_ref()
            .is_some_and(|token| token.is_empty())
    {
        return Err(remote_error(RemoteFolderErrorKind::InvalidResponse));
    }
    let folders = page
        .files
        .into_iter()
        .map(|file| folder(file, Some(&parent)))
        .collect::<EngineResult<Vec<_>>>()?;
    Ok(RemoteFolderPage {
        folders,
        next_page_token: page.next_page_token,
    })
}
fn provider_error(failure: GoogleApiFailure) -> EngineError {
    use GoogleApiError as G;
    let kind = match failure.kind {
        G::AuthenticationRequired
        | G::ReauthorizationRequired
        | G::InvalidGrant
        | G::InsufficientScope => RemoteFolderErrorKind::AuthorizationRequired,
        G::ApiDisabled => RemoteFolderErrorKind::ApiDisabled,
        G::PermissionDenied => RemoteFolderErrorKind::PermissionDenied,
        G::NotFoundOrInaccessible => RemoteFolderErrorKind::NotFound,
        G::Network | G::Timeout | G::RateLimited | G::QuotaExceeded | G::ProviderUnavailable => {
            RemoteFolderErrorKind::Unavailable
        }
        _ => RemoteFolderErrorKind::InvalidResponse,
    };
    let mut error = remote_error(kind);
    error.retryable = failure.retryable;
    error.recovery_url = failure.api_activation_url;
    error
}
fn folder(file: GoogleFile, parent: Option<&str>) -> EngineResult<RemoteFolder> {
    let invalid = || remote_error(RemoteFolderErrorKind::InvalidResponse);
    if file.mime_type.as_ref().map(|mime| mime.0.as_str()) != Some(FOLDER_MIME)
        || file.trashed != Some(false)
    {
        return Err(invalid());
    }
    if let Some(parent) = parent {
        if !file
            .parents
            .as_ref()
            .is_some_and(|parents| parents.iter().any(|id| id.0 == parent))
        {
            return Err(invalid());
        }
    }
    let id = file.id.ok_or_else(invalid)?.0;
    let name = file.name.ok_or_else(invalid)?;
    if id.is_empty() || name.is_empty() {
        return Err(invalid());
    }
    Ok(RemoteFolder {
        id,
        name,
        parent_id: parent.map(str::to_owned),
    })
}
