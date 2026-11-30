//! Account-scoped read-only browsing through existing Google Provider operations.
use super::*;
use crate::providers::google::folders;
use std::future::Future;

impl Engine {
    /// Revalidates one canonical folder ID under this account without changing Drive.
    /// Files, trashed folders, mismatched responses and inaccessible IDs are errors.
    pub async fn remote_folder(
        &self,
        account_id: AccountId,
        id: String,
    ) -> EngineResult<RemoteFolder> {
        if id.is_empty() {
            return Err(remote_error(RemoteFolderErrorKind::InvalidRequest));
        }
        self.remote_query(account_id, move |client, session| {
            folders::get(client, session, id)
        })
        .await
    }

    /// Resolves the canonical root ID using the selected account's credentials.
    /// Awaitable from GLib; never returns tokens or mutates remote files.
    pub async fn remote_folder_root(&self, account_id: AccountId) -> EngineResult<RemoteFolder> {
        self.remote_query(account_id, folders::root).await
    }
    /// Lists one page of non-trashed immediate folders. Missing metadata,
    /// unexpected parentage and incomplete searches fail rather than invent data.
    pub async fn list_remote_folders(
        &self,
        request: ListRemoteFoldersRequest,
    ) -> EngineResult<RemoteFolderPage> {
        if request.parent_id.is_empty()
            || request
                .page_token
                .as_ref()
                .is_some_and(|token| token.is_empty())
        {
            return Err(remote_error(RemoteFolderErrorKind::InvalidRequest));
        }
        self.remote_query(request.account_id, move |client, session| {
            folders::list(client, session, request.parent_id, request.page_token)
        })
        .await
    }
    /// Cancels the Drive read when its caller drops it or the account disconnects.
    /// Any credential refresh already underway keeps its lease until completion.
    async fn remote_query<T, F, Q>(&self, account_id: AccountId, query: F) -> EngineResult<T>
    where
        T: Send + 'static,
        F: FnOnce(GoogleDriveClient, GoogleSession) -> Q + Send + 'static,
        Q: Future<Output = EngineResult<T>> + Send + 'static,
    {
        let (caller, mut caller_dropped) = tokio::sync::oneshot::channel::<()>();
        let inner = self.inner.clone();
        let task = self.runtime().spawn(async move {
            let (_lease, mut disconnecting) = {
                let ownership = inner.ownership.account(&account_id);
                let _admission = ownership.admission.lock().await;
                (
                    ownership.gate.clone().read_owned().await,
                    ownership.cancel_queries.subscribe(),
                )
            };
            let cancelled = || remote_error(RemoteFolderErrorKind::Unavailable);
            if caller_dropped
                .try_recv()
                .is_err_and(|error| error == tokio::sync::oneshot::error::TryRecvError::Closed)
                || disconnecting.has_changed().unwrap_or(true)
            {
                return Err(cancelled());
            }
            let session = inner
                .accounts
                .acquire_session(AcquireSessionRequest { account_id })
                .await?;
            tokio::select! {
                biased;
                _ = &mut caller_dropped => Err(cancelled()),
                _ = disconnecting.changed() => Err(cancelled()),
                result = query(inner.client.clone(), session.session.google().clone()) => result,
            }
        });
        let result = task
            .await
            .map_err(|_| EngineError::new(EngineErrorKind::Internal))?;
        drop(caller);
        result
    }
}
pub(crate) fn remote_error(kind: RemoteFolderErrorKind) -> EngineError {
    let mut error = EngineError::new(EngineErrorKind::RemoteFolder(kind));
    error.retryable = kind == RemoteFolderErrorKind::Unavailable;
    error
}
