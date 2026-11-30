use super::*;

/// Google CommentId identifier.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CommentId(pub String);

/// Google ReplyId identifier.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ReplyId(pub String);

/// Typed contract for Comment.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleComment {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<CommentId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_time: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modified_time: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<GoogleUser>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolved: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deleted: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replies: Option<Vec<GoogleReply>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quoted_file_content: Option<GoogleQuotedContent>,
}

/// Typed contract for QuotedContent.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleQuotedContent {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mime_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

/// Typed contract for Reply.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleReply {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<ReplyId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_time: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modified_time: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<GoogleUser>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deleted: Option<bool>,
}

/// Typed contract for CommentWrite.
#[derive(Clone, Default, Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleCommentWrite {
    #[serde(skip_serializing_if = "GooglePatch::is_unchanged")]
    pub content: GooglePatch<String>,
    #[serde(skip_serializing_if = "GooglePatch::is_unchanged")]
    pub anchor: GooglePatch<String>,
}

/// Typed contract for ReplyWrite.
#[derive(Clone, Default, Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleReplyWrite {
    #[serde(skip_serializing_if = "GooglePatch::is_unchanged")]
    pub content: GooglePatch<String>,
    #[serde(skip_serializing_if = "GooglePatch::is_unchanged")]
    pub action: GooglePatch<String>,
}

/// Typed contract for CommentList.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleCommentList {
    #[serde(default)]
    pub comments: Vec<GoogleComment>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_page_token: Option<String>,
}

/// Typed contract for ReplyList.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleReplyList {
    #[serde(default)]
    pub replies: Vec<GoogleReply>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_page_token: Option<String>,
}

/// Typed contract for CommentOptions.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct CommentOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fields: Option<FieldMask>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub include_deleted: Option<bool>,
}

/// Typed contract for CommentListOptions.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct CommentListOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fields: Option<FieldMask>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_size: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub include_deleted: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_modified_time: Option<String>,
}

/// Typed contract for ReplyOptions.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ReplyOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fields: Option<FieldMask>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub include_deleted: Option<bool>,
}

/// Typed contract for ReplyListOptions.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ReplyListOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fields: Option<FieldMask>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_size: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub include_deleted: Option<bool>,
}

/// Public technical contract for Comments.
pub trait GoogleCommentsApi {
    /// See [`GoogleDriveClient::comments_create`] for protocol behavior and errors.
    fn comments_create(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        request: GoogleCommentWrite,
        options: CommentOptions,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleComment>> + Send;
    /// See [`GoogleDriveClient::comments_delete`] for protocol behavior and errors.
    fn comments_delete(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        comment_id: &CommentId,
    ) -> impl std::future::Future<Output = GoogleResult<()>> + Send;
    /// See [`GoogleDriveClient::comments_get`] for protocol behavior and errors.
    fn comments_get(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        comment_id: &CommentId,
        options: CommentOptions,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleComment>> + Send;
    /// See [`GoogleDriveClient::comments_list`] for protocol behavior and errors.
    fn comments_list(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        options: CommentListOptions,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleCommentList>> + Send;
    /// See [`GoogleDriveClient::comments_update`] for protocol behavior and errors.
    fn comments_update(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        comment_id: &CommentId,
        request: GoogleCommentWrite,
        options: CommentOptions,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleComment>> + Send;
}
impl GoogleCommentsApi for GoogleDriveClient {
    async fn comments_create(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        request: GoogleCommentWrite,
        options: CommentOptions,
    ) -> GoogleResult<GoogleComment> {
        GoogleDriveClient::comments_create(self, session, file_id, request, options).await
    }
    async fn comments_delete(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        comment_id: &CommentId,
    ) -> GoogleResult<()> {
        GoogleDriveClient::comments_delete(self, session, file_id, comment_id).await
    }
    async fn comments_get(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        comment_id: &CommentId,
        options: CommentOptions,
    ) -> GoogleResult<GoogleComment> {
        GoogleDriveClient::comments_get(self, session, file_id, comment_id, options).await
    }
    async fn comments_list(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        options: CommentListOptions,
    ) -> GoogleResult<GoogleCommentList> {
        GoogleDriveClient::comments_list(self, session, file_id, options).await
    }
    async fn comments_update(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        comment_id: &CommentId,
        request: GoogleCommentWrite,
        options: CommentOptions,
    ) -> GoogleResult<GoogleComment> {
        GoogleDriveClient::comments_update(self, session, file_id, comment_id, request, options)
            .await
    }
}

/// Public technical contract for Replies.
pub trait GoogleRepliesApi {
    /// See [`GoogleDriveClient::replies_create`] for protocol behavior and errors.
    fn replies_create(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        comment_id: &CommentId,
        request: GoogleReplyWrite,
        options: ReplyOptions,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleReply>> + Send;
    /// See [`GoogleDriveClient::replies_delete`] for protocol behavior and errors.
    fn replies_delete(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        comment_id: &CommentId,
        reply_id: &ReplyId,
    ) -> impl std::future::Future<Output = GoogleResult<()>> + Send;
    /// See [`GoogleDriveClient::replies_get`] for protocol behavior and errors.
    fn replies_get(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        comment_id: &CommentId,
        reply_id: &ReplyId,
        options: ReplyOptions,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleReply>> + Send;
    /// See [`GoogleDriveClient::replies_list`] for protocol behavior and errors.
    fn replies_list(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        comment_id: &CommentId,
        options: ReplyListOptions,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleReplyList>> + Send;
    /// See [`GoogleDriveClient::replies_update`] for protocol behavior and errors.
    fn replies_update(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        comment_id: &CommentId,
        reply_id: &ReplyId,
        request: GoogleReplyWrite,
        options: ReplyOptions,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleReply>> + Send;
}
impl GoogleRepliesApi for GoogleDriveClient {
    async fn replies_create(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        comment_id: &CommentId,
        request: GoogleReplyWrite,
        options: ReplyOptions,
    ) -> GoogleResult<GoogleReply> {
        GoogleDriveClient::replies_create(self, session, file_id, comment_id, request, options)
            .await
    }
    async fn replies_delete(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        comment_id: &CommentId,
        reply_id: &ReplyId,
    ) -> GoogleResult<()> {
        GoogleDriveClient::replies_delete(self, session, file_id, comment_id, reply_id).await
    }
    async fn replies_get(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        comment_id: &CommentId,
        reply_id: &ReplyId,
        options: ReplyOptions,
    ) -> GoogleResult<GoogleReply> {
        GoogleDriveClient::replies_get(self, session, file_id, comment_id, reply_id, options).await
    }
    async fn replies_list(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        comment_id: &CommentId,
        options: ReplyListOptions,
    ) -> GoogleResult<GoogleReplyList> {
        GoogleDriveClient::replies_list(self, session, file_id, comment_id, options).await
    }
    async fn replies_update(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        comment_id: &CommentId,
        reply_id: &ReplyId,
        request: GoogleReplyWrite,
        options: ReplyOptions,
    ) -> GoogleResult<GoogleReply> {
        GoogleDriveClient::replies_update(
            self, session, file_id, comment_id, reply_id, request, options,
        )
        .await
    }
}
