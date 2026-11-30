use super::*;

/// Google ApprovalId identifier.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ApprovalId(pub String);

/// Google ProposalId identifier.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ProposalId(pub String);

/// Typed contract for AccessProposal.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleAccessProposal {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_id: Option<FileId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proposal_id: Option<ProposalId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requester_email_address: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recipient_email_address: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub roles_and_views: Option<Vec<GoogleRoleAndView>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub create_time: Option<String>,
}

/// Typed contract for RoleAndView.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleRoleAndView {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub view: Option<String>,
}

/// Typed contract for Approval.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleApproval {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approval_id: Option<ApprovalId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_file_id: Option<FileId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub create_time: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modify_time: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub complete_time: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_time: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub initiator: Option<GoogleUser>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reviewer_responses: Option<Vec<GoogleApprovalReviewerResponse>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_content_change_behavior: Option<String>,
}

/// Typed contract for ApprovalReviewerResponse.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleApprovalReviewerResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reviewer: Option<GoogleUser>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub response: Option<String>,
}

/// Typed contract for AccessProposalList.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleAccessProposalList {
    #[serde(default)]
    pub access_proposals: Vec<GoogleAccessProposal>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_page_token: Option<String>,
}

/// Typed contract for ApprovalList.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleApprovalList {
    #[serde(default)]
    pub items: Vec<GoogleApproval>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_page_token: Option<String>,
}

/// Typed contract for ApproveApprovalRequest.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ApproveApprovalRequest {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// Typed contract for CancelApprovalRequest.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct CancelApprovalRequest {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// Typed contract for CommentApprovalRequest.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct CommentApprovalRequest {
    pub message: String,
}

/// Typed contract for DeclineApprovalRequest.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DeclineApprovalRequest {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// Typed contract for ReassignApprovalRequest.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ReassignApprovalRequest {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replace_reviewers: Option<Vec<GoogleReplaceReviewer>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub add_reviewers: Option<Vec<GoogleAddReviewer>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// Typed contract for ReplaceReviewer.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleReplaceReviewer {
    pub removed_reviewer_email: String,
    pub added_reviewer_email: String,
}

/// Typed contract for AddReviewer.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleAddReviewer {
    pub added_reviewer_email: String,
}

/// Typed contract for StartApprovalRequest.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct StartApprovalRequest {
    #[serde(default)]
    pub reviewer_emails: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lock_file: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_time: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_content_change_behavior: Option<String>,
}

/// Typed contract for ApprovalReviewer.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct GoogleApprovalReviewer {
    pub email_address: String,
}

/// Typed contract for ResolveAccessProposalRequest.
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ResolveAccessProposalRequest {
    pub action: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub view: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub send_notification: Option<bool>,
}

/// Public technical contract for Accessproposals.
pub trait GoogleAccessproposalsApi {
    /// See [`GoogleDriveClient::access_proposals_get`] for protocol behavior and errors.
    fn access_proposals_get(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        proposal_id: &ProposalId,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleAccessProposal>> + Send;
    /// See [`GoogleDriveClient::access_proposals_list`] for protocol behavior and errors.
    fn access_proposals_list(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        options: PageOptions,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleAccessProposalList>> + Send;
    /// See [`GoogleDriveClient::access_proposals_resolve`] for protocol behavior and errors.
    fn access_proposals_resolve(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        proposal_id: &ProposalId,
        request: ResolveAccessProposalRequest,
    ) -> impl std::future::Future<Output = GoogleResult<()>> + Send;
}
impl GoogleAccessproposalsApi for GoogleDriveClient {
    async fn access_proposals_get(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        proposal_id: &ProposalId,
    ) -> GoogleResult<GoogleAccessProposal> {
        GoogleDriveClient::access_proposals_get(self, session, file_id, proposal_id).await
    }
    async fn access_proposals_list(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        options: PageOptions,
    ) -> GoogleResult<GoogleAccessProposalList> {
        GoogleDriveClient::access_proposals_list(self, session, file_id, options).await
    }
    async fn access_proposals_resolve(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        proposal_id: &ProposalId,
        request: ResolveAccessProposalRequest,
    ) -> GoogleResult<()> {
        GoogleDriveClient::access_proposals_resolve(self, session, file_id, proposal_id, request)
            .await
    }
}

/// Public technical contract for Approvals.
pub trait GoogleApprovalsApi {
    /// See [`GoogleDriveClient::approvals_approve`] for protocol behavior and errors.
    fn approvals_approve(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        approval_id: &ApprovalId,
        request: ApproveApprovalRequest,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleApproval>> + Send;
    /// See [`GoogleDriveClient::approvals_cancel`] for protocol behavior and errors.
    fn approvals_cancel(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        approval_id: &ApprovalId,
        request: CancelApprovalRequest,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleApproval>> + Send;
    /// See [`GoogleDriveClient::approvals_comment`] for protocol behavior and errors.
    fn approvals_comment(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        approval_id: &ApprovalId,
        request: CommentApprovalRequest,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleApproval>> + Send;
    /// See [`GoogleDriveClient::approvals_decline`] for protocol behavior and errors.
    fn approvals_decline(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        approval_id: &ApprovalId,
        request: DeclineApprovalRequest,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleApproval>> + Send;
    /// See [`GoogleDriveClient::approvals_get`] for protocol behavior and errors.
    fn approvals_get(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        approval_id: &ApprovalId,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleApproval>> + Send;
    /// See [`GoogleDriveClient::approvals_list`] for protocol behavior and errors.
    fn approvals_list(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        options: PageOptions,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleApprovalList>> + Send;
    /// See [`GoogleDriveClient::approvals_reassign`] for protocol behavior and errors.
    fn approvals_reassign(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        approval_id: &ApprovalId,
        request: ReassignApprovalRequest,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleApproval>> + Send;
    /// See [`GoogleDriveClient::approvals_start`] for protocol behavior and errors.
    fn approvals_start(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        request: StartApprovalRequest,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleApproval>> + Send;
}
impl GoogleApprovalsApi for GoogleDriveClient {
    async fn approvals_approve(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        approval_id: &ApprovalId,
        request: ApproveApprovalRequest,
    ) -> GoogleResult<GoogleApproval> {
        GoogleDriveClient::approvals_approve(self, session, file_id, approval_id, request).await
    }
    async fn approvals_cancel(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        approval_id: &ApprovalId,
        request: CancelApprovalRequest,
    ) -> GoogleResult<GoogleApproval> {
        GoogleDriveClient::approvals_cancel(self, session, file_id, approval_id, request).await
    }
    async fn approvals_comment(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        approval_id: &ApprovalId,
        request: CommentApprovalRequest,
    ) -> GoogleResult<GoogleApproval> {
        GoogleDriveClient::approvals_comment(self, session, file_id, approval_id, request).await
    }
    async fn approvals_decline(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        approval_id: &ApprovalId,
        request: DeclineApprovalRequest,
    ) -> GoogleResult<GoogleApproval> {
        GoogleDriveClient::approvals_decline(self, session, file_id, approval_id, request).await
    }
    async fn approvals_get(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        approval_id: &ApprovalId,
    ) -> GoogleResult<GoogleApproval> {
        GoogleDriveClient::approvals_get(self, session, file_id, approval_id).await
    }
    async fn approvals_list(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        options: PageOptions,
    ) -> GoogleResult<GoogleApprovalList> {
        GoogleDriveClient::approvals_list(self, session, file_id, options).await
    }
    async fn approvals_reassign(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        approval_id: &ApprovalId,
        request: ReassignApprovalRequest,
    ) -> GoogleResult<GoogleApproval> {
        GoogleDriveClient::approvals_reassign(self, session, file_id, approval_id, request).await
    }
    async fn approvals_start(
        &self,
        session: &GoogleSession,
        file_id: &FileId,
        request: StartApprovalRequest,
    ) -> GoogleResult<GoogleApproval> {
        GoogleDriveClient::approvals_start(self, session, file_id, request).await
    }
}
