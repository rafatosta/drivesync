//! Accounts-owned adaptation of existing provider contracts; no HTTP here.
use super::*;
use crate::providers::google::*;
use credentials::Credentials;
/// An already obtained provider authorization. Secret fields remain private.
pub struct ProviderAuthorizationHandle {
    pub(super) provider: ProviderId,
    pub(super) tokens: GoogleTokenResponse,
    pub(super) google_oauth: Option<GoogleOAuthConfig>,
}
impl ProviderAuthorizationHandle {
    pub(crate) fn google_with_client(
        tokens: GoogleTokenResponse,
        config: GoogleOAuthConfig,
    ) -> Self {
        Self {
            provider: ProviderId("google".into()),
            tokens,
            google_oauth: Some(config),
        }
    }
    /// Consumes the technical result obtained through Google's provider API.
    /// Does not perform consent, code exchange or any network request.
    pub fn google(tokens: GoogleTokenResponse) -> Self {
        Self {
            provider: ProviderId("google".into()),
            tokens,
            google_oauth: None,
        }
    }
}
impl std::fmt::Debug for ProviderAuthorizationHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ProviderAuthorizationHandle { .. }")
    }
}
/// Opaque session context, exposing only the provider-specific safe session.
#[derive(Debug)]
pub struct ProviderSessionHandle {
    pub(super) google: GoogleSession,
}
impl ProviderSessionHandle {
    /// Borrows the provider session without exposing its access token.
    pub fn google(&self) -> &GoogleSession {
        &self.google
    }
}
pub(super) struct Identity {
    pub subject: String,
    pub email: Option<String>,
    pub name: Option<String>,
}
/// Internal dependency seam, not a universal trait added to Providers.
pub(super) trait Access: Send + Sync {
    fn credentials_available(&self, _value: &Credentials) -> bool {
        true
    }
    fn identity(&self, runtime: &tokio::runtime::Handle, access: &str) -> AccountsResult<Identity>;
    fn refresh(
        &self,
        runtime: &tokio::runtime::Handle,
        value: &Credentials,
    ) -> AccountsResult<GoogleTokenResponse>;
}
