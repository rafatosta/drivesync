//! Google identity lookup and token refresh for Accounts.
use super::provider::{Access, Identity};
use super::{credentials::Credentials, AccountsError, AccountsFailure, AccountsResult};
use crate::providers::google::*;

pub(super) struct GoogleAccess {
    pub client: GoogleDriveClient,
    pub config: GoogleOAuthConfig,
}
fn failure(error: GoogleApiFailure) -> AccountsFailure {
    let kind = match error.kind {
        GoogleApiError::InvalidGrant
        | GoogleApiError::AuthenticationRequired
        | GoogleApiError::ReauthorizationRequired
        | GoogleApiError::PermissionDenied
        | GoogleApiError::InsufficientScope => AccountsError::AuthorizationFailed,
        _ => AccountsError::ProviderUnavailable,
    };
    let mut failure = AccountsFailure::new(kind);
    failure.retryable = error.retryable;
    failure
}
impl Access for GoogleAccess {
    fn credentials_available(&self, value: &Credentials) -> bool {
        match &value.google_oauth {
            Some(config) => !config.client_id.is_empty(),
            None => !self.config.client_id.is_empty(),
        }
    }
    fn identity(&self, runtime: &tokio::runtime::Handle, access: &str) -> AccountsResult<Identity> {
        let session = GoogleSession::new("identity-verification", access);
        let info = runtime
            .block_on(self.client.get_userinfo(&session))
            .map_err(failure)?;
        Ok(Identity {
            subject: info.sub,
            email: info.email,
            name: info.name,
        })
    }
    fn refresh(
        &self,
        runtime: &tokio::runtime::Handle,
        value: &Credentials,
    ) -> AccountsResult<GoogleTokenResponse> {
        let token = value
            .refresh
            .as_deref()
            .ok_or_else(|| AccountsFailure::new(AccountsError::AuthorizationFailed))?;
        let config = value.google_oauth.as_ref().unwrap_or(&self.config);
        if config.client_id.is_empty() {
            return Err(AccountsFailure::new(AccountsError::AuthorizationFailed));
        }
        runtime
            .block_on(self.client.refresh_access_token(config, token))
            .map_err(failure)
    }
}
