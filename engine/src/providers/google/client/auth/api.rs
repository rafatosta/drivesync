use super::super::*;

/// Public technical contract for OAuth.
pub trait GoogleOAuthApi {
    /// See [`GoogleDriveClient::load_google_config`] for protocol behavior and errors.
    fn load_google_config(
        &self,
        sources: GoogleConfigSources,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleOAuthConfig>> + Send;
    /// See [`GoogleDriveClient::authorization_request`] for protocol behavior and errors.
    fn authorization_request(
        &self,
        config: &GoogleOAuthConfig,
        request: GoogleAuthorizationRequest,
    ) -> GoogleResult<GoogleAuthorizationUrl>;
    /// See [`GoogleDriveClient::exchange_authorization_code`] for protocol behavior and errors.
    fn exchange_authorization_code(
        &self,
        config: &GoogleOAuthConfig,
        code: &str,
        redirect_uri: &str,
        pkce_verifier: &str,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleTokenResponse>> + Send;
    /// See [`GoogleDriveClient::refresh_access_token`] for protocol behavior and errors.
    fn refresh_access_token(
        &self,
        config: &GoogleOAuthConfig,
        refresh_token: &str,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleTokenResponse>> + Send;
    /// See [`GoogleDriveClient::revoke_token`] for protocol behavior and errors.
    fn revoke_token(
        &self,
        token: &str,
    ) -> impl std::future::Future<Output = GoogleResult<()>> + Send;
    /// See [`GoogleDriveClient::get_userinfo`] for protocol behavior and errors.
    fn get_userinfo(
        &self,
        session: &GoogleSession,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleUserInfo>> + Send;
    /// See [`GoogleDriveClient::validate_id_token`] for protocol behavior and errors.
    fn validate_id_token(
        &self,
        id_token: &str,
        validation: GoogleIdTokenValidation,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleIdClaims>> + Send;
    /// See [`GoogleDriveClient::get_oidc_discovery`] for protocol behavior and errors.
    fn get_oidc_discovery(
        &self,
    ) -> impl std::future::Future<Output = GoogleResult<GoogleOidcDiscovery>> + Send;
    /// See [`GoogleDriveClient::get_oidc_keys`] for protocol behavior and errors.
    fn get_oidc_keys(&self)
        -> impl std::future::Future<Output = GoogleResult<GoogleJwkSet>> + Send;
}
impl GoogleOAuthApi for GoogleDriveClient {
    async fn load_google_config(
        &self,
        sources: GoogleConfigSources,
    ) -> GoogleResult<GoogleOAuthConfig> {
        GoogleDriveClient::load_google_config(self, sources).await
    }
    fn authorization_request(
        &self,
        config: &GoogleOAuthConfig,
        request: GoogleAuthorizationRequest,
    ) -> GoogleResult<GoogleAuthorizationUrl> {
        GoogleDriveClient::authorization_request(self, config, request)
    }
    async fn exchange_authorization_code(
        &self,
        config: &GoogleOAuthConfig,
        code: &str,
        redirect_uri: &str,
        pkce_verifier: &str,
    ) -> GoogleResult<GoogleTokenResponse> {
        GoogleDriveClient::exchange_authorization_code(
            self,
            config,
            code,
            redirect_uri,
            pkce_verifier,
        )
        .await
    }
    async fn refresh_access_token(
        &self,
        config: &GoogleOAuthConfig,
        refresh_token: &str,
    ) -> GoogleResult<GoogleTokenResponse> {
        GoogleDriveClient::refresh_access_token(self, config, refresh_token).await
    }
    async fn revoke_token(&self, token: &str) -> GoogleResult<()> {
        GoogleDriveClient::revoke_token(self, token).await
    }
    async fn get_userinfo(&self, session: &GoogleSession) -> GoogleResult<GoogleUserInfo> {
        GoogleDriveClient::get_userinfo(self, session).await
    }
    async fn validate_id_token(
        &self,
        id_token: &str,
        validation: GoogleIdTokenValidation,
    ) -> GoogleResult<GoogleIdClaims> {
        GoogleDriveClient::validate_id_token(self, id_token, validation).await
    }
    async fn get_oidc_discovery(&self) -> GoogleResult<GoogleOidcDiscovery> {
        GoogleDriveClient::get_oidc_discovery(self).await
    }
    async fn get_oidc_keys(&self) -> GoogleResult<GoogleJwkSet> {
        GoogleDriveClient::get_oidc_keys(self).await
    }
}
