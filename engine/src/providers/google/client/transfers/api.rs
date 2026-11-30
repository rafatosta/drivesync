use super::super::*;

/// Public technical contract for Transfer.
pub trait GoogleTransferApi {
    /// See [`GoogleDriveClient::get_file_bytes`] for protocol behavior and errors.
    fn get_file_bytes(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        range: Option<GoogleByteRange>,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleDownloadStream>> + Send;
    /// See [`GoogleDriveClient::get_revision_bytes`] for protocol behavior and errors.
    fn get_revision_bytes(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        revision_id: &RevisionId,
        range: Option<GoogleByteRange>,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleDownloadStream>> + Send;
    /// See [`GoogleDriveClient::export_file_bytes`] for protocol behavior and errors.
    fn export_file_bytes(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        mime_type: &MimeType,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleDownloadStream>> + Send;
    /// See [`GoogleDriveClient::start_resumable_create`] for protocol behavior and errors.
    fn start_resumable_create(
        &self,
        session: &GoogleSession,
        request: GoogleFileWrite,
        options: FileCreateOptions,
        total_bytes: Option<u64>,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleUploadSession>> + Send;
    /// See [`GoogleDriveClient::start_resumable_update`] for protocol behavior and errors.
    fn start_resumable_update(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        request: GoogleFileWrite,
        options: FileUpdateOptions,
        total_bytes: Option<u64>,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleUploadSession>> + Send;
    /// See [`GoogleDriveClient::upload_chunk`] for protocol behavior and errors.
    fn upload_chunk(
        &self,
        session: &GoogleSession,
        upload: &GoogleUploadSession,
        chunk: GoogleUploadChunk,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleUploadProgress>> + Send;
    /// See [`GoogleDriveClient::query_upload_progress`] for protocol behavior and errors.
    fn query_upload_progress(
        &self,
        session: &GoogleSession,
        upload: &GoogleUploadSession,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleUploadProgress>> + Send;
    /// See [`GoogleDriveClient::trash_file`] for protocol behavior and errors.
    fn trash_file(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleFile>> + Send;
    /// See [`GoogleDriveClient::rename_file`] for protocol behavior and errors.
    fn rename_file(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        name: &str,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleFile>> + Send;
    /// See [`GoogleDriveClient::move_file`] for protocol behavior and errors.
    fn move_file(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        add_parent: &FileId,
        remove_parents: &[FileId],
    ) -> impl std::future::Future<Output = GoogleResult<GoogleFile>> + Send;
}
impl GoogleTransferApi for GoogleDriveClient {
    async fn get_file_bytes(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        range: Option<GoogleByteRange>,
    ) -> GoogleResult<GoogleDownloadStream> {
        GoogleDriveClient::get_file_bytes(self, session, file_id, range).await
    }
    async fn get_revision_bytes(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        revision_id: &RevisionId,
        range: Option<GoogleByteRange>,
    ) -> GoogleResult<GoogleDownloadStream> {
        GoogleDriveClient::get_revision_bytes(self, session, file_id, revision_id, range).await
    }
    async fn export_file_bytes(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        mime_type: &MimeType,
    ) -> GoogleResult<GoogleDownloadStream> {
        GoogleDriveClient::export_file_bytes(self, session, file_id, mime_type).await
    }
    async fn start_resumable_create(
        &self,
        session: &GoogleSession,
        request: GoogleFileWrite,
        options: FileCreateOptions,
        total_bytes: Option<u64>,
    ) -> GoogleResult<GoogleUploadSession> {
        GoogleDriveClient::start_resumable_create(self, session, request, options, total_bytes)
            .await
    }
    async fn start_resumable_update(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        request: GoogleFileWrite,
        options: FileUpdateOptions,
        total_bytes: Option<u64>,
    ) -> GoogleResult<GoogleUploadSession> {
        GoogleDriveClient::start_resumable_update(
            self,
            session,
            file_id,
            request,
            options,
            total_bytes,
        )
        .await
    }
    async fn upload_chunk(
        &self,
        session: &GoogleSession,
        upload: &GoogleUploadSession,
        chunk: GoogleUploadChunk,
    ) -> GoogleResult<GoogleUploadProgress> {
        GoogleDriveClient::upload_chunk(self, session, upload, chunk).await
    }
    async fn query_upload_progress(
        &self,
        session: &GoogleSession,
        upload: &GoogleUploadSession,
    ) -> GoogleResult<GoogleUploadProgress> {
        GoogleDriveClient::query_upload_progress(self, session, upload).await
    }
    async fn trash_file(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
    ) -> GoogleResult<GoogleFile> {
        GoogleDriveClient::trash_file(self, session, file_id).await
    }
    async fn rename_file(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        name: &str,
    ) -> GoogleResult<GoogleFile> {
        GoogleDriveClient::rename_file(self, session, file_id, name).await
    }
    async fn move_file(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        add_parent: &FileId,
        remove_parents: &[FileId],
    ) -> GoogleResult<GoogleFile> {
        GoogleDriveClient::move_file(self, session, file_id, add_parent, remove_parents).await
    }
}
