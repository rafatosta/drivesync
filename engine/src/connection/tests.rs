//! Public boundary checks; no desktop credentials or real Google service.
use super::*;
#[tokio::test]
async fn open_without_oauth_preserves_local_use() {
    let directory = std::env::temp_dir().join(format!(
        "connection-empty-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let engine = Engine::open(EngineConfig {
        data_directory: directory.clone(),
        application_id: "test.connection".into(),
        google_oauth_file: None,
    })
    .await
    .unwrap();
    assert!(engine
        .list_accounts(ListAccountsRequest { provider: None })
        .await
        .unwrap()
        .accounts
        .is_empty());
    assert_eq!(
        engine
            .begin_google_sign_in(BeginGoogleSignInRequest { account_id: None })
            .await
            .unwrap_err()
            .kind,
        EngineErrorKind::AuthorizationUnavailable
    );
    drop(engine);
    std::fs::remove_dir_all(directory).unwrap();
}

use crate::accounts::tests::http_support as http;
use http::{Reply, Server};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
struct Fixture {
    directory: PathBuf,
    engine: Engine,
    server: Server,
}
impl Fixture {
    async fn new(replies: Vec<Reply>) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let directory = std::env::temp_dir().join(format!(
            "connection-flow-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let file = directory.join("oauth.json");
        std::fs::write(&file, r#"{"installed":{"client_id":"synthetic-client","redirect_uris":["http://127.0.0.1/"]}}"#).unwrap();
        let server = Server::start(replies);
        let client = GoogleDriveClient::with_base_urls(
            format!("{}/drive/v3", server.base),
            format!("{}/upload/drive/v3", server.base),
        )
        .unwrap()
        .with_oauth_base(&server.base)
        .unwrap();
        let mut engine = Engine::open_with_client(
            EngineConfig {
                data_directory: directory.join("accounts"),
                application_id: "test.connection".into(),
                google_oauth_file: Some(file),
            },
            Some(client),
        )
        .await
        .unwrap();
        crate::accounts::tests::use_isolated_vault(
            &mut Arc::get_mut(&mut engine.inner).unwrap().accounts,
        );
        Arc::get_mut(&mut engine.inner).unwrap().sources_enabled = false;
        Self {
            directory,
            engine,
            server,
        }
    }
    async fn begin(&self, account_id: Option<AccountId>) -> BeginGoogleSignInResult {
        self.engine
            .begin_google_sign_in(BeginGoogleSignInRequest { account_id })
            .await
            .unwrap()
    }
    async fn callback(begin: &BeginGoogleSignInResult, query: Option<&str>) -> String {
        let url = reqwest::Url::parse(&begin.authorization_url).unwrap();
        let values: HashMap<_, _> = url.query_pairs().into_owned().collect();
        let redirect = reqwest::Url::parse(&values["redirect_uri"]).unwrap();
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", redirect.port().unwrap()))
            .await
            .unwrap();
        let query = query
            .map(str::to_owned)
            .unwrap_or_else(|| format!("state={}&code=synthetic-code", values["state"]));
        let request = format!(
            "GET {}?{query} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
            redirect.path()
        );
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut bytes = Vec::new();
        stream.read_to_end(&mut bytes).await.unwrap();
        String::from_utf8(bytes).unwrap()
    }
    async fn waiting(&self, id: &GoogleSignInId) {
        loop {
            if self.engine.inner.attempts.lock().unwrap()[id].finishing() {
                break;
            }
            tokio::task::yield_now().await;
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}
fn replies(subject: &str) -> Vec<Reply> {
    vec![
        Reply::json(
            200,
            r#"{"access_token":"synthetic-access-secret","token_type":"Bearer","expires_in":3600,"refresh_token":"synthetic-refresh-secret"}"#,
        ),
        Reply::json(
            200,
            &format!(r#"{{"sub":"{subject}","email":"user@example.invalid","name":"Original"}}"#),
        ),
    ]
}
#[tokio::test]
async fn valid_callback_persists_via_accounts_and_pkce_stays_internal() {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
    use sha2::{Digest, Sha256};
    let f = Fixture::new(replies("stable-user")).await;
    let begin = f.begin(None).await;
    let url = reqwest::Url::parse(&begin.authorization_url).unwrap();
    let params: HashMap<_, _> = url.query_pairs().into_owned().collect();
    assert_eq!(
        params["scope"],
        "openid email profile https://www.googleapis.com/auth/drive"
    );
    assert_eq!(params["code_challenge_method"], "S256");
    assert!(!params.contains_key("code_verifier"));
    assert!(f.server.requests.lock().unwrap().is_empty());
    let engine = f.engine.clone();
    let id = begin.connection_id.clone();
    let finish = tokio::spawn(async move {
        engine
            .finish_google_sign_in(FinishGoogleSignInRequest { connection_id: id })
            .await
    });
    let response = Fixture::callback(&begin, None).await;
    assert!(response.starts_with("HTTP/1.1 200"));
    assert!(response.contains("Content-Type: text/html; charset=utf-8"));
    let scheme = match option_env!("DRIVESYNC_APP_ID") {
        Some("com.rtosta.DriveSync") => "drivesync",
        _ => "drivesync-devel",
    };
    assert!(response.contains(&format!("href=\"{scheme}://return\"")));
    assert!(!response.contains("synthetic-code"));
    assert!(!response.contains(&params["state"]));
    let (headers, body) = response.split_once("\r\n\r\n").unwrap();
    assert!(headers.contains(&format!("Content-Length: {}\r\n", body.len())));
    let result = finish.await.unwrap().unwrap();
    assert!(result.created);
    assert_eq!(result.account.provider_user_id, "stable-user");
    assert_eq!(
        f.engine
            .list_accounts(ListAccountsRequest { provider: None })
            .await
            .unwrap()
            .accounts,
        vec![result.account.clone()]
    );
    let result = f
        .engine
        .update_account(UpdateAccountRequest {
            account_id: result.account.id,
            display_name: Some("Local name".into()),
        })
        .await
        .unwrap();
    assert_eq!(result.account.display_name.as_deref(), Some("Local name"));
    assert_eq!(
        f.engine
            .finish_google_sign_in(FinishGoogleSignInRequest {
                connection_id: begin.connection_id
            })
            .await
            .unwrap_err()
            .kind,
        EngineErrorKind::AttemptNotFound
    );
    let requests = f.server.requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].path(), "/token");
    assert_eq!(requests[1].path(), "/v1/userinfo");
    let form = reqwest::Url::parse(&format!(
        "http://localhost/?{}",
        String::from_utf8_lossy(&requests[0].body)
    ))
    .unwrap();
    let fields: HashMap<_, _> = form.query_pairs().into_owned().collect();
    assert_eq!(
        URL_SAFE_NO_PAD.encode(Sha256::digest(fields["code_verifier"].as_bytes())),
        params["code_challenge"]
    );
}
#[tokio::test]
async fn invalid_callback_does_not_exchange_and_concurrent_finish_is_rejected() {
    let f = Fixture::new(replies("stable-user")).await;
    let begin = f.begin(None).await;
    let engine = f.engine.clone();
    let id = begin.connection_id.clone();
    let finish = tokio::spawn(async move {
        engine
            .finish_google_sign_in(FinishGoogleSignInRequest { connection_id: id })
            .await
    });
    f.waiting(&begin.connection_id).await;
    assert_eq!(
        f.engine
            .finish_google_sign_in(FinishGoogleSignInRequest {
                connection_id: begin.connection_id.clone()
            })
            .await
            .unwrap_err()
            .kind,
        EngineErrorKind::AlreadyInProgress
    );
    assert!(
        Fixture::callback(&begin, Some("state=incorrect&code=private-code"))
            .await
            .starts_with("HTTP/1.1 400")
    );
    assert!(f.server.requests.lock().unwrap().is_empty());
    let url = reqwest::Url::parse(&begin.authorization_url).unwrap();
    let values: HashMap<_, _> = url.query_pairs().into_owned().collect();
    assert!(Fixture::callback(
        &begin,
        Some(&format!(
            "state={}&state={}&code=x",
            values["state"], values["state"]
        ))
    )
    .await
    .starts_with("HTTP/1.1 400"));
    assert!(Fixture::callback(&begin, None)
        .await
        .starts_with("HTTP/1.1 200"));
    finish.await.unwrap().unwrap();
}
#[tokio::test]
async fn cancellation_expiration_and_provider_denial_preserve_empty_accounts() {
    let f = Fixture::new(vec![]).await;
    let begin = f.begin(None).await;
    let engine = f.engine.clone();
    let id = begin.connection_id.clone();
    let finish = tokio::spawn(async move {
        engine
            .finish_google_sign_in(FinishGoogleSignInRequest { connection_id: id })
            .await
    });
    f.waiting(&begin.connection_id).await;
    assert!(
        f.engine
            .cancel_google_sign_in(CancelGoogleSignInRequest {
                connection_id: begin.connection_id.clone()
            })
            .cancelled
    );
    assert!(
        !f.engine
            .cancel_google_sign_in(CancelGoogleSignInRequest {
                connection_id: begin.connection_id
            })
            .cancelled
    );
    assert_eq!(
        finish.await.unwrap().unwrap_err().kind,
        EngineErrorKind::Cancelled
    );
    let begin = f.begin(None).await;
    let engine = f.engine.clone();
    let id = begin.connection_id.clone();
    let finish = tokio::spawn(async move {
        engine
            .finish_google_sign_in(FinishGoogleSignInRequest { connection_id: id })
            .await
    });
    f.waiting(&begin.connection_id).await;
    f.engine.inner.attempts.lock().unwrap()[&begin.connection_id].expire();
    assert_eq!(
        finish.await.unwrap().unwrap_err().kind,
        EngineErrorKind::TimedOut
    );
    let begin = f.begin(None).await;
    let engine = f.engine.clone();
    let id = begin.connection_id.clone();
    let finish = tokio::spawn(async move {
        engine
            .finish_google_sign_in(FinishGoogleSignInRequest { connection_id: id })
            .await
    });
    let params: HashMap<_, _> = reqwest::Url::parse(&begin.authorization_url)
        .unwrap()
        .query_pairs()
        .into_owned()
        .collect();
    Fixture::callback(
        &begin,
        Some(&format!("state={}&error=access_denied", params["state"])),
    )
    .await;
    assert_eq!(
        finish.await.unwrap().unwrap_err().kind,
        EngineErrorKind::AuthorizationDenied
    );
    assert!(f
        .engine
        .list_accounts(ListAccountsRequest { provider: None })
        .await
        .unwrap()
        .accounts
        .is_empty());
    assert!(f.server.requests.lock().unwrap().is_empty());
}
#[test]
fn boundary_can_be_awaited_without_a_tokio_context() {
    // A small std-only executor drives this future, as GLib would in production.
    struct Wake(std::thread::Thread);
    impl std::task::Wake for Wake {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
        let waker = std::task::Waker::from(Arc::new(Wake(std::thread::current())));
        let mut context = std::task::Context::from_waker(&waker);
        let mut future = std::pin::pin!(future);
        loop {
            match future.as_mut().poll(&mut context) {
                std::task::Poll::Ready(value) => return value,
                std::task::Poll::Pending => std::thread::park(),
            }
        }
    }
    let directory =
        std::env::temp_dir().join(format!("connection-no-runtime-{}", std::process::id()));
    let engine = block_on(Engine::open(EngineConfig {
        data_directory: directory.clone(),
        application_id: "test.no-runtime".into(),
        google_oauth_file: None,
    }))
    .unwrap();
    assert!(
        block_on(engine.list_accounts(ListAccountsRequest { provider: None }))
            .unwrap()
            .accounts
            .is_empty()
    );
    assert_eq!(
        block_on(engine.remote_folder_root(AccountId("absent".into())))
            .unwrap_err()
            .kind,
        EngineErrorKind::Accounts(AccountsError::NotFound)
    );
    drop(engine);
    std::fs::remove_dir_all(directory).unwrap();
}

#[tokio::test]
async fn reauthorization_checks_identity_and_failed_exchange_is_not_retried() {
    let mut sequence = replies("stable-user");
    sequence.extend(replies("different-user"));
    sequence.extend(replies("stable-user"));
    let f = Fixture::new(sequence).await;
    let begin = f.begin(None).await;
    let engine = f.engine.clone();
    let id = begin.connection_id.clone();
    let finish = tokio::spawn(async move {
        engine
            .finish_google_sign_in(FinishGoogleSignInRequest { connection_id: id })
            .await
    });
    Fixture::callback(&begin, None).await;
    let account = finish.await.unwrap().unwrap().account;
    let begin = f.begin(Some(account.id.clone())).await;
    let engine = f.engine.clone();
    let id = begin.connection_id.clone();
    let finish = tokio::spawn(async move {
        engine
            .finish_google_sign_in(FinishGoogleSignInRequest { connection_id: id })
            .await
    });
    Fixture::callback(&begin, None).await;
    assert_eq!(
        finish.await.unwrap().unwrap_err().kind,
        EngineErrorKind::Accounts(AccountsError::IdentityMismatch)
    );
    let begin = f.begin(Some(account.id.clone())).await;
    let engine = f.engine.clone();
    let id = begin.connection_id.clone();
    let finish = tokio::spawn(async move {
        engine
            .finish_google_sign_in(FinishGoogleSignInRequest { connection_id: id })
            .await
    });
    Fixture::callback(&begin, None).await;
    assert_eq!(finish.await.unwrap().unwrap().account.id, account.id);
    assert_eq!(
        f.engine
            .list_accounts(ListAccountsRequest { provider: None })
            .await
            .unwrap()
            .accounts
            .len(),
        1
    );
    let f = Fixture::new(vec![Reply::json(503, "private-provider-secret")]).await;
    let begin = f.begin(None).await;
    let engine = f.engine.clone();
    let id = begin.connection_id.clone();
    let finish = tokio::spawn(async move {
        engine
            .finish_google_sign_in(FinishGoogleSignInRequest { connection_id: id })
            .await
    });
    Fixture::callback(&begin, None).await;
    let error = finish.await.unwrap().unwrap_err();
    assert_eq!(error.kind, EngineErrorKind::ProviderUnavailable);
    assert!(!error.message.contains("private-provider-secret"));
    assert_eq!(f.server.requests.lock().unwrap().len(), 1);
    assert!(f
        .engine
        .list_accounts(ListAccountsRequest { provider: None })
        .await
        .unwrap()
        .accounts
        .is_empty());
}

#[tokio::test]
async fn disconnect_is_local_isolated_idempotent_and_excludes_authorization() {
    let mut sequence = replies("first-user");
    sequence.extend(replies("second-user"));
    let f = Fixture::new(sequence).await;
    let mut accounts = Vec::new();
    for _ in 0..2 {
        let begin = f.begin(None).await;
        let engine = f.engine.clone();
        let id = begin.connection_id.clone();
        let finishing = tokio::spawn(async move {
            engine
                .finish_google_sign_in(FinishGoogleSignInRequest { connection_id: id })
                .await
        });
        Fixture::callback(&begin, None).await;
        accounts.push(finishing.await.unwrap().unwrap().account);
    }
    let user_file = f.directory.join("personal-document.txt");
    std::fs::write(&user_file, b"preserved local content").unwrap();
    // An addition may resolve to an existing account, so even its unknown
    // identity must exclude removal until the attempt is cancelled/completed.
    let pending = f.begin(None).await;
    let failure = f
        .engine
        .disconnect_account(RemoveAccountRequest {
            account_id: accounts[0].id.clone(),
        })
        .await
        .unwrap_err();
    assert_eq!(
        failure.kind,
        EngineErrorKind::Accounts(AccountsError::AccountInUse)
    );
    assert!(
        f.engine
            .cancel_google_sign_in(CancelGoogleSignInRequest {
                connection_id: pending.connection_id
            })
            .cancelled
    );
    assert!(
        f.engine
            .disconnect_account(RemoveAccountRequest {
                account_id: accounts[0].id.clone()
            })
            .await
            .unwrap()
            .removed
    );
    assert!(
        !f.engine
            .disconnect_account(RemoveAccountRequest {
                account_id: accounts[0].id.clone()
            })
            .await
            .unwrap()
            .removed
    );
    assert_eq!(
        f.engine
            .list_accounts(ListAccountsRequest { provider: None })
            .await
            .unwrap()
            .accounts,
        vec![accounts[1].clone()]
    );
    assert_eq!(
        std::fs::read(&user_file).unwrap(),
        b"preserved local content"
    );
    assert_eq!(f.server.requests.lock().unwrap().len(), 4);
    assert_eq!(
        f.engine
            .begin_google_sign_in(BeginGoogleSignInRequest {
                account_id: Some(accounts[0].id.clone())
            })
            .await
            .unwrap_err()
            .kind,
        EngineErrorKind::Accounts(AccountsError::NotFound)
    );
}

impl Fixture {
    async fn sign_in(&self) -> Account {
        let begin = self.begin(None).await;
        let engine = self.engine.clone();
        let id = begin.connection_id.clone();
        let finish = tokio::spawn(async move {
            engine
                .finish_google_sign_in(FinishGoogleSignInRequest { connection_id: id })
                .await
        });
        Self::callback(&begin, None).await;
        finish.await.unwrap().unwrap().account
    }
}
#[tokio::test]
async fn remote_folders_use_account_session_canonical_root_and_page_tokens() {
    let mut sequence = replies("folder-user");
    sequence.extend([
        Reply::json(200, r#"{"id":"canonical-root","name":"My Drive","mimeType":"application/vnd.google-apps.folder","trashed":false}"#),
        Reply::json(200, r#"{"files":[{"id":"child","name":"Folder","mimeType":"application/vnd.google-apps.folder","parents":["canonical-root"],"trashed":false}],"nextPageToken":"opaque+/page","incompleteSearch":false}"#),
        Reply::json(200, r#"{"files":[],"incompleteSearch":false}"#),
    ]);
    let f = Fixture::new(sequence).await;
    let account = f.sign_in().await;
    let root = f
        .engine
        .remote_folder_root(account.id.clone())
        .await
        .unwrap();
    assert_eq!(root.id, "canonical-root");
    assert_eq!(root.parent_id, None);
    let first = f
        .engine
        .list_remote_folders(ListRemoteFoldersRequest {
            account_id: account.id.clone(),
            parent_id: root.id.clone(),
            page_token: None,
        })
        .await
        .unwrap();
    assert_eq!(
        first.folders[0].parent_id.as_deref(),
        Some("canonical-root")
    );
    let last = f
        .engine
        .list_remote_folders(ListRemoteFoldersRequest {
            account_id: account.id.clone(),
            parent_id: root.id,
            page_token: first.next_page_token,
        })
        .await
        .unwrap();
    assert!(last.folders.is_empty());
    assert!(last.next_page_token.is_none());
    let error = f
        .engine
        .remote_folder_root(AccountId("unknown-account".into()))
        .await
        .unwrap_err();
    assert_eq!(
        error.kind,
        EngineErrorKind::Accounts(AccountsError::NotFound)
    );
    let requests = f.server.requests.lock().unwrap();
    assert_eq!(requests.len(), 5);
    assert_eq!(requests[2].path(), "/drive/v3/files/root");
    for request in &requests[2..] {
        assert_eq!(request.method, "GET");
        assert_eq!(
            request.header("authorization"),
            Some("Bearer synthetic-access-secret")
        );
    }
    let query: HashMap<_, _> = requests[3].decoded_query().into_iter().collect();
    assert_eq!(query["q"], "'canonical-root' in parents and mimeType = 'application/vnd.google-apps.folder' and trashed = false");
    assert!(query["fields"].contains("parents"));
    assert!(query["fields"].contains("nextPageToken"));
    let query: HashMap<_, _> = requests[4].decoded_query().into_iter().collect();
    assert_eq!(query["pageToken"], "opaque+/page");
}
#[tokio::test]
async fn remote_errors_do_not_leak_provider_text_or_trigger_retries() {
    let mut sequence = replies("folder-user");
    sequence.extend([
        Reply::json(403, r#"{"error":{"message":"private-secret","details":[{"@type":"type.googleapis.com/google.rpc.ErrorInfo","reason":"ACCESS_TOKEN_SCOPE_INSUFFICIENT"}]}}"#),
        Reply::json(403, r#"{"error":{"message":"private-secret"}}"#),
        Reply::json(404, "private-secret"),
        Reply::json(503, "private-secret"),
    ]);
    let f = Fixture::new(sequence).await;
    let account = f.sign_in().await;
    for expected in [
        RemoteFolderErrorKind::AuthorizationRequired,
        RemoteFolderErrorKind::PermissionDenied,
        RemoteFolderErrorKind::NotFound,
        RemoteFolderErrorKind::Unavailable,
    ] {
        let error = f
            .engine
            .remote_folder_root(account.id.clone())
            .await
            .unwrap_err();
        assert_eq!(error.kind, EngineErrorKind::RemoteFolder(expected));
        assert!(!format!("{error:?}").contains("private-secret"));
    }
    assert_eq!(f.server.requests.lock().unwrap().len(), 6);
}
#[tokio::test]
async fn malformed_and_incomplete_folder_pages_fail_closed_and_ids_are_escaped() {
    let mut sequence = replies("folder-user");
    for json in [
        r#"{"files":[],"incompleteSearch":true}"#,
        r#"{"files":[{"id":"child","name":"Folder","mimeType":"application/vnd.google-apps.folder","parents":["different"],"trashed":false}]}"#,
        r#"{"files":[{"name":"Folder","mimeType":"application/vnd.google-apps.folder","parents":["x'\\"],"trashed":false}]}"#,
        r#"{"files":[],"nextPageToken":""}"#,
    ] {
        sequence.push(Reply::json(200, json));
    }
    let f = Fixture::new(sequence).await;
    let account = f.sign_in().await;
    for _ in 0..4 {
        let error = f
            .engine
            .list_remote_folders(ListRemoteFoldersRequest {
                account_id: account.id.clone(),
                parent_id: "x'\\".into(),
                page_token: None,
            })
            .await
            .unwrap_err();
        assert_eq!(
            error.kind,
            EngineErrorKind::RemoteFolder(RemoteFolderErrorKind::InvalidResponse)
        );
    }
    let requests = f.server.requests.lock().unwrap();
    let query: HashMap<_, _> = requests[2].decoded_query().into_iter().collect();
    assert!(query["q"].starts_with("'x\\'\\\\' in parents"));
}
#[tokio::test]
async fn disconnect_cancels_its_folder_query_and_reauthorization() {
    let mut sequence = replies("folder-user");
    sequence.extend(replies("other-user"));
    let mut reply = Reply::json(
        200,
        r#"{"id":"root","name":"Drive","mimeType":"application/vnd.google-apps.folder","trashed":false}"#,
    );
    reply.delay = std::time::Duration::from_secs(5);
    sequence.push(reply);
    let f = Fixture::new(sequence).await;
    let account = f.sign_in().await;
    let other = f.sign_in().await;
    let reauthorization = f.begin(Some(account.id.clone())).await;
    let other_reauthorization = f.begin(Some(other.id.clone())).await;
    let engine = f.engine.clone();
    let id = account.id.clone();
    let query = tokio::spawn(async move { engine.remote_folder_root(id).await });
    let deadline = std::time::Duration::from_secs(2);
    tokio::time::timeout(deadline, async {
        while f.server.requests.lock().unwrap().len() < 5 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();

    assert!(
        tokio::time::timeout(
            deadline,
            f.engine.disconnect_account(RemoveAccountRequest {
                account_id: account.id,
            }),
        )
        .await
        .unwrap()
        .unwrap()
        .removed
    );
    assert!(query.await.unwrap().is_err());
    assert!(
        !f.engine
            .cancel_google_sign_in(CancelGoogleSignInRequest {
                connection_id: reauthorization.connection_id,
            })
            .cancelled
    );
    assert!(
        f.engine
            .cancel_google_sign_in(CancelGoogleSignInRequest {
                connection_id: other_reauthorization.connection_id,
            })
            .cancelled
    );
}

#[tokio::test]
async fn remote_queries_keep_account_credentials_separate() {
    let mut sequence = replies("first-user");
    let mut second = replies("second-user");
    second[0] = Reply::json(
        200,
        r#"{"access_token":"second-access-secret","token_type":"Bearer","expires_in":3600,"refresh_token":"second-refresh-secret"}"#,
    );
    sequence.extend(second);
    for _ in 0..2 {
        sequence.push(Reply::json(200, r#"{"id":"root","name":"Drive","mimeType":"application/vnd.google-apps.folder","trashed":false}"#));
    }
    let f = Fixture::new(sequence).await;
    let first = f.sign_in().await;
    let second = f.sign_in().await;
    f.engine.remote_folder_root(first.id).await.unwrap();
    f.engine.remote_folder_root(second.id).await.unwrap();
    let requests = f.server.requests.lock().unwrap();
    assert_eq!(
        requests[4].header("authorization"),
        Some("Bearer synthetic-access-secret")
    );
    assert_eq!(
        requests[5].header("authorization"),
        Some("Bearer second-access-secret")
    );
}
#[tokio::test]
async fn remote_queries_renew_expired_credentials_through_accounts() {
    let mut sequence = replies("folder-user");
    sequence[0] = Reply::json(
        200,
        r#"{"access_token":"old-secret","token_type":"Bearer","expires_in":1,"refresh_token":"refresh-secret"}"#,
    );
    sequence.extend([
        Reply::json(200, r#"{"access_token":"renewed-secret","token_type":"Bearer","expires_in":3600}"#),
        Reply::json(200, r#"{"sub":"folder-user","email":"user@example.invalid"}"#),
        Reply::json(200, r#"{"id":"root","name":"Drive","mimeType":"application/vnd.google-apps.folder","trashed":false}"#),
    ]);
    let f = Fixture::new(sequence).await;
    let account = f.sign_in().await;
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    f.engine.remote_folder_root(account.id).await.unwrap();
    let requests = f.server.requests.lock().unwrap();
    assert_eq!(requests[2].path(), "/token");
    assert_eq!(
        requests[4].header("authorization"),
        Some("Bearer renewed-secret")
    );
}

#[tokio::test]
async fn final_folder_validation_checks_exact_id_and_rejects_files_and_missing_folders() {
    let mut sequence = replies("setup-validation-user");
    sequence.extend([
        Reply::json(200, r#"{"id":"chosen-folder","name":"Chosen","mimeType":"application/vnd.google-apps.folder","trashed":false}"#),
        Reply::json(200, r#"{"id":"file","name":"Document","mimeType":"text/plain","trashed":false}"#),
        Reply::json(404, r#"{"error":{"code":404,"message":"missing"}}"#),
    ]);
    let f = Fixture::new(sequence).await;
    let account = f.sign_in().await;
    let folder = f
        .engine
        .remote_folder(account.id.clone(), "chosen-folder".into())
        .await
        .unwrap();
    assert_eq!(folder.id, "chosen-folder");
    assert_eq!(
        f.engine
            .remote_folder(account.id.clone(), "file".into())
            .await
            .unwrap_err()
            .kind,
        EngineErrorKind::RemoteFolder(RemoteFolderErrorKind::InvalidResponse)
    );
    assert_eq!(
        f.engine
            .remote_folder(account.id, "gone".into())
            .await
            .unwrap_err()
            .kind,
        EngineErrorKind::RemoteFolder(RemoteFolderErrorKind::NotFound)
    );
    assert_eq!(
        f.server.requests.lock().unwrap()[2].path(),
        "/drive/v3/files/chosen-folder"
    );
}

impl Fixture {
    async fn connected(&self) -> Account {
        let begin = self.begin(None).await;
        let engine = self.engine.clone();
        let id = begin.connection_id.clone();
        let finish = tokio::spawn(async move {
            engine
                .finish_google_sign_in(FinishGoogleSignInRequest { connection_id: id })
                .await
        });
        Fixture::callback(&begin, None).await;
        finish.await.unwrap().unwrap().account
    }
    fn sync_request(&self, account: &Account) -> crate::StartSynchronizationRequest {
        let root = self.directory.join("local-root");
        std::fs::create_dir_all(&root).unwrap();
        crate::StartSynchronizationRequest {
            max_concurrent_operations: std::num::NonZeroUsize::MIN,
            on_demand: false,
            account_id: account.id.clone(),
            local_root: root,
            remote_root_id: crate::models::RemoteId("remote-root".into()),
        }
    }
}
#[tokio::test]
async fn coordination_start_is_idempotent_with_sources_isolated() {
    use crate::{SynchronizationActivity, SynchronizationErrorKind, SynchronizationState};
    let fixture = Fixture::new(replies("sync-user")).await;
    let account = fixture.connected().await;
    let request = fixture.sync_request(&account);
    let before = fixture.server.requests.lock().unwrap().len();
    let status = fixture
        .engine
        .start_synchronization(request.clone())
        .await
        .unwrap();
    assert_eq!(status.state, SynchronizationState::Waiting);
    assert_eq!(status.activity, SynchronizationActivity::Observing);
    assert!(status.progress.is_none());
    let mut subscription = fixture
        .engine
        .subscribe_synchronization(account.id.clone())
        .await
        .unwrap();
    fixture
        .engine
        .start_synchronization(request.clone())
        .await
        .unwrap();
    let mut changed = request.clone();
    changed.remote_root_id.0 = "another-root".into();
    assert_eq!(
        fixture
            .engine
            .start_synchronization(changed.clone())
            .await
            .unwrap_err()
            .kind,
        EngineErrorKind::Synchronization(SynchronizationErrorKind::AlreadyRunning)
    );
    assert_eq!(
        fixture
            .engine
            .stop_synchronization(account.id.clone())
            .await
            .unwrap()
            .state,
        SynchronizationState::Stopped
    );
    assert_eq!(
        subscription.changed().await.unwrap().state,
        SynchronizationState::Stopped
    );
    fixture.engine.start_synchronization(changed).await.unwrap();
    assert_eq!(fixture.server.requests.lock().unwrap().len(), before);
    assert!(fixture.directory.join("accounts.synchronization").is_dir());
    assert_eq!(
        fixture
            .engine
            .list_accounts(ListAccountsRequest { provider: None })
            .await
            .unwrap()
            .accounts,
        vec![account.clone()]
    );
    fixture
        .engine
        .stop_synchronization(account.id)
        .await
        .unwrap();
}
#[tokio::test]
async fn observation_ingress_uses_context_and_defers_without_inventing_the_other_side() {
    use crate::detectors::{Observation, ObservationCoverage, RemoteObservation};
    use crate::models::*;
    use crate::{SynchronizationIssueKind, SynchronizationState};
    let fixture = Fixture::new(replies("observed-user")).await;
    let account = fixture.connected().await;
    fixture
        .engine
        .start_synchronization(fixture.sync_request(&account))
        .await
        .unwrap();
    let scope = {
        let sessions = fixture.engine.inner.synchronizations.lock().await;
        sessions[&account.id].orchestrator.config().clone()
    };
    let observed = RemoteObservation {
        account_id: account.id.clone(),
        provider_id: account.provider.clone(),
        sync_root_id: scope.sync_root_id,
        state: FileState::Present,
        remote_id: Some(RemoteId("observed".into())),
        name: Evidence::Known("file".into()),
        parents: Evidence::Known(vec![RemoteId("remote-root".into())]),
        mime_type: Evidence::Known("text/plain".into()),
        size: Evidence::Known(5),
        checksum: Evidence::NotCollected,
        version: Evidence::Known(1),
        modified_time: Evidence::NotCollected,
        trashed: Evidence::Known(false),
        capabilities: Evidence::NotCollected,
        observed_at: Timestamp { unix_millis: 1 },
        coverage: ObservationCoverage::Complete,
        page_token: None,
        event: None,
    };
    let mut subscription = fixture
        .engine
        .subscribe_synchronization(account.id.clone())
        .await
        .unwrap();
    let mut wrong = observed.clone();
    wrong.account_id = AccountId("wrong".into());
    assert_eq!(
        fixture
            .engine
            .observe(account.id.clone(), Observation::Remote(wrong))
            .await
            .unwrap_err()
            .kind,
        EngineErrorKind::Synchronization(crate::SynchronizationErrorKind::InvalidObservation)
    );
    fixture
        .engine
        .observe(account.id.clone(), Observation::Remote(observed))
        .await
        .unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        loop {
            if subscription.current().issue.is_some() {
                break;
            }
            subscription.changed().await.unwrap();
        }
    })
    .await
    .unwrap();
    let status = subscription.current();
    assert_eq!(status.state, SynchronizationState::Waiting);
    assert_eq!(
        status.current_item.unwrap().display_name.as_deref(),
        Some("file")
    );
    assert_eq!(
        status.issue.unwrap().kind,
        SynchronizationIssueKind::Deferred
    );
    assert_eq!(fixture.server.requests.lock().unwrap().len(), 2);
    fixture
        .engine
        .stop_synchronization(account.id)
        .await
        .unwrap();
}
#[tokio::test]
async fn disconnect_stops_the_account_worker_without_touching_local_files() {
    let fixture = Fixture::new(replies("disconnect-sync-user")).await;
    let account = fixture.connected().await;
    let request = fixture.sync_request(&account);
    std::fs::write(request.local_root.join("kept"), b"user data").unwrap();
    fixture
        .engine
        .start_synchronization(request.clone())
        .await
        .unwrap();
    let mut subscription = fixture
        .engine
        .subscribe_synchronization(account.id.clone())
        .await
        .unwrap();
    let mut global = fixture.engine.subscribe_synchronization_view();
    let mut scoped = fixture
        .engine
        .subscribe_account_synchronization_view(&account.id)
        .unwrap();
    fixture
        .engine
        .disconnect_account(RemoveAccountRequest {
            account_id: account.id.clone(),
        })
        .await
        .unwrap();
    assert!(global.changed().await.unwrap().accounts.is_empty());
    assert_eq!(
        scoped.changed().await.unwrap().state.lifecycle,
        crate::sync_view::Lifecycle::Closed
    );
    assert!(scoped.changed().await.is_none());
    assert_eq!(
        subscription.changed().await.unwrap().state,
        crate::SynchronizationState::Stopped
    );
    assert_eq!(
        std::fs::read(request.local_root.join("kept")).unwrap(),
        b"user data"
    );
    assert!(fixture
        .engine
        .subscribe_synchronization(account.id)
        .await
        .is_err());
}
#[tokio::test]
async fn invalid_synchronization_configuration_has_no_filesystem_effect() {
    let fixture = Fixture::new(vec![]).await;
    let request = crate::StartSynchronizationRequest {
        max_concurrent_operations: std::num::NonZeroUsize::MIN,
        on_demand: false,
        account_id: AccountId("missing".into()),
        local_root: PathBuf::from("relative"),
        remote_root_id: crate::models::RemoteId("remote-root".into()),
    };
    assert_eq!(
        fixture
            .engine
            .start_synchronization(request)
            .await
            .unwrap_err()
            .kind,
        EngineErrorKind::Synchronization(crate::SynchronizationErrorKind::InvalidConfiguration)
    );
    assert!(!fixture.directory.join("accounts.synchronization").exists());
    assert!(fixture.server.requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn synchronization_subscription_and_lifecycle_work_without_a_caller_runtime() {
    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        struct WakeThread(std::thread::Thread);
        impl std::task::Wake for WakeThread {
            fn wake(self: Arc<Self>) {
                self.0.unpark();
            }
            fn wake_by_ref(self: &Arc<Self>) {
                self.0.unpark();
            }
        }
        let waker = std::task::Waker::from(Arc::new(WakeThread(std::thread::current())));
        let mut context = std::task::Context::from_waker(&waker);
        let mut future = std::pin::pin!(future);
        loop {
            match future.as_mut().poll(&mut context) {
                std::task::Poll::Ready(value) => return value,
                std::task::Poll::Pending => std::thread::park(),
            }
        }
    }
    let fixture = Fixture::new(replies("no-caller-runtime")).await;
    let account = fixture.connected().await;
    let request = fixture.sync_request(&account);
    let engine = fixture.engine.clone();
    std::thread::spawn(move || {
        assert!(tokio::runtime::Handle::try_current().is_err());
        let mut global = engine.subscribe_synchronization_view();
        let mut account_view = engine
            .subscribe_account_synchronization_view(&account.id)
            .unwrap();
        let first = account_view.current();
        assert_eq!(
            first.state.lifecycle,
            crate::sync_view::Lifecycle::NotStarted
        );
        block_on(engine.start_synchronization(request)).unwrap();
        assert!(block_on(account_view.changed()).unwrap().revision > first.revision);
        assert_eq!(block_on(global.changed()).unwrap().active_accounts, 1);
        let mut subscription =
            block_on(engine.subscribe_synchronization(account.id.clone())).unwrap();
        assert_eq!(
            subscription.current().state,
            crate::SynchronizationState::Waiting
        );
        block_on(engine.stop_synchronization(account.id)).unwrap();
        assert_eq!(
            block_on(account_view.changed()).unwrap().state.lifecycle,
            crate::sync_view::Lifecycle::Closed
        );
        assert_eq!(
            block_on(subscription.changed()).unwrap().state,
            crate::SynchronizationState::Stopped
        );
    })
    .join()
    .unwrap();
}

#[tokio::test]
async fn active_account_scopes_reject_overlapping_local_trees_and_stop_independently() {
    let mut responses = replies("scope-a");
    responses.extend(replies("scope-b"));
    let fixture = Fixture::new(responses).await;
    let mut roster = fixture.engine.subscribe_synchronization_view();
    assert!(roster.current().accounts.is_empty());
    let account_a = fixture.connected().await;
    assert_eq!(roster.changed().await.unwrap().accounts.len(), 1);
    let account_b = fixture.connected().await;
    let configured = roster.changed().await.unwrap();
    assert_eq!(configured.accounts.len(), 2);
    assert_eq!(
        configured.state.summary,
        crate::sync_view::Summary::NotStarted
    );
    let root_a = fixture.sync_request(&account_a);
    fixture
        .engine
        .start_synchronization(root_a.clone())
        .await
        .unwrap();
    let mut root_b = fixture.sync_request(&account_b);
    assert_eq!(
        fixture
            .engine
            .start_synchronization(root_b.clone())
            .await
            .unwrap_err()
            .kind,
        EngineErrorKind::Synchronization(crate::SynchronizationErrorKind::RootInUse)
    );
    root_b.local_root = root_a.local_root.join("nested");
    std::fs::create_dir(&root_b.local_root).unwrap();
    assert_eq!(
        fixture
            .engine
            .start_synchronization(root_b.clone())
            .await
            .unwrap_err()
            .kind,
        EngineErrorKind::Synchronization(crate::SynchronizationErrorKind::RootInUse)
    );
    root_b.local_root = fixture.directory.join("independent-root");
    std::fs::create_dir(&root_b.local_root).unwrap();
    fixture.engine.start_synchronization(root_b).await.unwrap();
    let mut slow = fixture
        .engine
        .subscribe_account_synchronization_view(&account_a.id)
        .unwrap();
    let old = slow.current();
    let other = fixture
        .engine
        .account_synchronization_view(&account_b.id)
        .unwrap();
    let global = fixture.engine.synchronization_view();
    assert_eq!(global.active_accounts, 2);
    assert_ne!(
        global.state.convergence,
        crate::sync_view::Convergence::Confirmed
    );
    assert!(Arc::ptr_eq(&global.accounts[&account_b.id], &other));
    let active = fixture.engine.synchronization_snapshots().await;
    assert_eq!(active.accounts.len(), 2);
    let a = &active.accounts[&account_a.id].root;
    let b = &active.accounts[&account_b.id].root;
    assert_ne!(a.session, b.session);
    assert_ne!(a.scope.root, b.scope.root);
    assert_eq!(a.scope.account, account_a.id);
    assert_eq!(b.scope.account, account_b.id);
    fixture
        .engine
        .stop_synchronization(account_a.id.clone())
        .await
        .unwrap();
    assert_eq!(
        fixture
            .engine
            .synchronization_status(account_b.id.clone())
            .await
            .unwrap()
            .state,
        crate::SynchronizationState::Waiting
    );
    let stopped = fixture.engine.synchronization_snapshots().await;
    assert_eq!(
        stopped.accounts[&account_a.id].root.lifecycle,
        crate::orchestrator::consolidation::Lifecycle::Closed
    );
    assert_ne!(
        stopped.accounts[&account_b.id].root.lifecycle,
        crate::orchestrator::consolidation::Lifecycle::Closed
    );
    assert_eq!(stopped.accounts[&account_b.id].root.session, b.session);
    fixture.engine.start_synchronization(root_a).await.unwrap();
    let restarted = fixture.engine.synchronization_snapshots().await;
    let newest = slow.changed().await.unwrap();
    assert!(newest.revision > old.revision);
    assert_ne!(
        newest.root.as_ref().unwrap().session,
        old.root.as_ref().unwrap().session
    );
    let replacement = &restarted.accounts[&account_a.id].root;
    assert_eq!(replacement.scope, a.scope);
    assert_ne!(replacement.session, a.session);
    assert_eq!(replacement.work.operations.admitted, 0);
    assert!(replacement.audit.is_none());
    fixture
        .engine
        .stop_synchronization(account_a.id)
        .await
        .unwrap();
    fixture
        .engine
        .stop_synchronization(account_b.id)
        .await
        .unwrap();
}

#[tokio::test]
async fn managed_workers_run_without_monitors_and_monitors_follow_reconfiguration() {
    use crate::{SynchronizationErrorKind, SynchronizationState};
    use std::time::Duration;

    let mut responses = replies("managed-a");
    responses.extend(replies("managed-b"));
    let fixture = Fixture::new(responses).await;
    let engine = &fixture.engine;
    let account_a = fixture.connected().await;
    let account_b = fixture.connected().await;
    let mut root_a = fixture.sync_request(&account_a);
    let mut root_b = fixture.sync_request(&account_b);
    root_b.local_root = fixture.directory.join("independent-root");
    std::fs::create_dir(&root_b.local_root).unwrap();

    engine
        .configure_synchronization(root_a.clone())
        .await
        .unwrap();
    engine
        .configure_synchronization(root_b.clone())
        .await
        .unwrap();
    let mut monitor = engine.monitor_synchronization(account_a.id.clone());
    let initial = monitor.current().await.unwrap();
    assert_eq!(initial.state, SynchronizationState::Waiting);
    let revision = monitor.binding_revision();
    assert_eq!(
        engine
            .configure_synchronization(root_a.clone())
            .await
            .unwrap(),
        initial
    );
    assert_eq!(monitor.current().await.unwrap(), initial);
    assert_eq!(monitor.binding_revision(), revision);
    {
        let mut other_profile = engine.monitor_synchronization(account_b.id.clone());
        assert_eq!(
            other_profile.current().await.unwrap().state,
            SynchronizationState::Waiting
        );
    }
    assert_eq!(
        engine
            .synchronization_status(account_b.id.clone())
            .await
            .unwrap()
            .state,
        SynchronizationState::Waiting
    );

    root_a.local_root = root_b.local_root.clone();
    assert_eq!(
        engine
            .configure_synchronization(root_a.clone())
            .await
            .unwrap_err()
            .kind,
        EngineErrorKind::Synchronization(SynchronizationErrorKind::RootInUse),
    );
    tokio::time::timeout(Duration::from_secs(2), monitor.changed())
        .await
        .unwrap();
    assert_eq!(
        monitor.current().await.unwrap_err().kind,
        EngineErrorKind::Synchronization(SynchronizationErrorKind::RootInUse)
    );
    assert_eq!(
        engine
            .synchronization_status(account_a.id.clone())
            .await
            .unwrap()
            .state,
        SynchronizationState::Stopped
    );
    assert_eq!(
        engine
            .synchronization_status(account_b.id.clone())
            .await
            .unwrap()
            .state,
        SynchronizationState::Waiting
    );

    root_a.local_root = fixture.directory.join("replacement-root");
    std::fs::create_dir(&root_a.local_root).unwrap();
    let replacement = engine.configure_synchronization(root_a).await.unwrap();
    tokio::time::timeout(Duration::from_secs(2), monitor.changed())
        .await
        .unwrap();
    assert_eq!(monitor.current().await.unwrap(), replacement);
    assert_ne!(monitor.binding_revision(), revision);
    drop(monitor);
    engine.stop_synchronization(account_a.id).await.unwrap();
    engine.stop_synchronization(account_b.id).await.unwrap();
}

#[tokio::test]
async fn functional_sources_start_from_engine_and_stop_without_mutating_user_files() {
    let mut responses = replies("functional-sources");
    responses.extend(vec![Reply::json(200,r#"{"startPageToken":"start"}"#),Reply::json(200,r#"{"id":"remote-root","mimeType":"application/vnd.google-apps.folder","trashed":false,"capabilities":{"canListChildren":true}}"#),Reply::json(200,r#"{"files":[],"incompleteSearch":false}"#),Reply::json(200,r#"{"id":"remote-root","mimeType":"application/vnd.google-apps.folder","trashed":false,"capabilities":{"canListChildren":true}}"#)]);
    let mut f = Fixture::new(responses).await;
    Arc::get_mut(&mut f.engine.inner).unwrap().sources_enabled = true;
    let account = f.connected().await;
    let request = f.sync_request(&account);
    std::fs::write(request.local_root.join("file"), b"preserved").unwrap();
    f.engine
        .start_synchronization(request.clone())
        .await
        .unwrap();
    let mut status = f
        .engine
        .subscribe_synchronization(account.id.clone())
        .await
        .unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        loop {
            let current = status.current();
            if f.server.requests.lock().unwrap().len() == 6
                && current
                    .current_item
                    .as_ref()
                    .and_then(|item| item.local_path.as_deref())
                    == Some(std::path::Path::new("file"))
                && current.issue.is_some()
            {
                break;
            }
            status.changed().await.unwrap();
        }
    })
    .await
    .unwrap();
    assert_eq!(
        std::fs::read(request.local_root.join("file")).unwrap(),
        b"preserved"
    );
    let names: std::collections::BTreeSet<_> = std::fs::read_dir(&request.local_root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, [".drivesync".into(), "file".into()].into());
    let stopped = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        f.engine.stop_synchronization(account.id),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(stopped.state, crate::SynchronizationState::Stopped);
    assert!(f.server.requests.lock().unwrap()[2..]
        .iter()
        .all(|request| request.method == "GET"));
}
#[tokio::test]
async fn disconnect_cancels_remote_collection_and_preserves_local_files() {
    let mut responses = replies("stop-sources");
    let mut delayed = Reply::json(200, r#"{"startPageToken":"start"}"#);
    delayed.delay = std::time::Duration::from_secs(2);
    responses.push(delayed);
    let mut f = Fixture::new(responses).await;
    Arc::get_mut(&mut f.engine.inner).unwrap().sources_enabled = true;
    let account = f.connected().await;
    let request = f.sync_request(&account);
    std::fs::write(request.local_root.join("kept"), b"preserved").unwrap();
    f.engine
        .start_synchronization(request.clone())
        .await
        .unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while f.server.requests.lock().unwrap().len() < 3 {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    tokio::time::timeout(
        std::time::Duration::from_secs(1),
        f.engine.disconnect_account(RemoveAccountRequest {
            account_id: account.id,
        }),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(
        std::fs::read(request.local_root.join("kept")).unwrap(),
        b"preserved"
    );
}

#[tokio::test]
async fn scoped_source_captures_reconcile_three_levels_without_mutations_or_adoption() {
    let mut responses = replies("scoped-captures");
    let root = || {
        Reply::json(
            200,
            r#"{"id":"remote-root","mimeType":"application/vnd.google-apps.folder","trashed":false,"capabilities":{"canListChildren":true}}"#,
        )
    };
    responses.extend([Reply::json(200, r#"{"startPageToken":"start"}"#), root()]);
    for (id, parent, directory) in [
        ("a", "remote-root", true),
        ("b", "a", true),
        ("c", "b", true),
        ("file", "c", false),
    ] {
        responses.push(Reply::json(200,&serde_json::json!({"files":[{"id":id,"name":id,"parents":[parent],"mimeType":if directory {"application/vnd.google-apps.folder"} else {"text/plain"},"trashed":false,"capabilities":{"canListChildren":true}}],"incompleteSearch":false}).to_string()));
    }
    responses.push(root());
    let mut fixture = Fixture::new(responses).await;
    Arc::get_mut(&mut fixture.engine.inner)
        .unwrap()
        .sources_enabled = true;
    let account = fixture.connected().await;
    let request = fixture.sync_request(&account);
    std::fs::create_dir_all(request.local_root.join("a/b/c")).unwrap();
    std::fs::write(request.local_root.join("a/b/c/file"), b"preserved").unwrap();
    fixture
        .engine
        .start_synchronization(request.clone())
        .await
        .unwrap();
    let mut subscription = fixture
        .engine
        .subscribe_synchronization(account.id.clone())
        .await
        .unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        loop {
            if fixture.server.requests.lock().unwrap().len() == 9
                && subscription.current().issue.is_some()
            {
                break;
            }
            subscription.changed().await.unwrap();
        }
    })
    .await
    .unwrap();
    let scope = {
        let sessions = fixture.engine.inner.synchronizations.lock().await;
        sessions[&account.id]
            .orchestrator
            .config()
            .sync_root_id
            .clone()
    };
    fixture
        .engine
        .stop_synchronization(account.id.clone())
        .await
        .unwrap();
    assert_eq!(
        std::fs::read(request.local_root.join("a/b/c/file")).unwrap(),
        b"preserved"
    );
    assert!(fixture.server.requests.lock().unwrap()[2..]
        .iter()
        .all(|r| r.method == "GET"));
    let inventory = crate::inventory::Inventory::open(crate::inventory::InventoryConfig {
        directory: synchronization::directory(&fixture.directory.join("accounts")),
        account_id: account.id.clone(),
    })
    .unwrap();
    assert!(inventory
        .enumerate(crate::inventory::models::InventoryScopeQuery {
            account_id: account.id,
            sync_root_id: scope
        })
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn initial_association_authorization_is_explicit_scoped_and_not_retained_after_stop() {
    let fixture = Fixture::new(replies("association-authorization")).await;
    let account = fixture.connected().await;
    let request = fixture.sync_request(&account);
    fixture
        .engine
        .start_synchronization(request.clone())
        .await
        .unwrap();
    assert_eq!(
        fixture
            .engine
            .start_synchronization_with_initial_association(request.clone())
            .await
            .unwrap_err()
            .kind,
        EngineErrorKind::Synchronization(crate::SynchronizationErrorKind::AlreadyRunning)
    );
    fixture
        .engine
        .stop_synchronization(account.id.clone())
        .await
        .unwrap();
    fixture
        .engine
        .start_synchronization_with_initial_association(request.clone())
        .await
        .unwrap();
    {
        let sessions = fixture.engine.inner.synchronizations.lock().await;
        assert!(
            sessions[&account.id]
                .orchestrator
                .config()
                .initial_association_authorized
        );
    }
    fixture
        .engine
        .stop_synchronization(account.id.clone())
        .await
        .unwrap();
    fixture.engine.start_synchronization(request).await.unwrap();
    {
        let sessions = fixture.engine.inner.synchronizations.lock().await;
        assert!(
            !sessions[&account.id]
                .orchestrator
                .config()
                .initial_association_authorized
        );
    }
    fixture
        .engine
        .stop_synchronization(account.id)
        .await
        .unwrap();
}

#[tokio::test]
async fn trash_authorization_is_explicit_scoped_and_not_retained_after_stop() {
    let fixture = Fixture::new(replies("trash-authorization")).await;
    let account = fixture.connected().await;
    let request = fixture.sync_request(&account);
    fixture
        .engine
        .start_synchronization(request.clone())
        .await
        .unwrap();
    assert_eq!(
        fixture
            .engine
            .start_synchronization_with_trash_propagation(request.clone())
            .await
            .unwrap_err()
            .kind,
        EngineErrorKind::Synchronization(crate::SynchronizationErrorKind::AlreadyRunning)
    );
    fixture
        .engine
        .stop_synchronization(account.id.clone())
        .await
        .unwrap();
    fixture
        .engine
        .start_synchronization_with_trash_propagation(request.clone())
        .await
        .unwrap();
    {
        let sessions = fixture.engine.inner.synchronizations.lock().await;
        assert!(
            sessions[&account.id]
                .orchestrator
                .config()
                .trash_propagation_authorized
        );
    }
    fixture
        .engine
        .stop_synchronization(account.id.clone())
        .await
        .unwrap();
    fixture.engine.start_synchronization(request).await.unwrap();
    {
        let sessions = fixture.engine.inner.synchronizations.lock().await;
        assert!(
            !sessions[&account.id]
                .orchestrator
                .config()
                .trash_propagation_authorized
        );
    }
    fixture
        .engine
        .stop_synchronization(account.id)
        .await
        .unwrap();
}

#[tokio::test]
async fn stopped_scope_rejects_replaced_root_and_allows_explicit_new_configuration() {
    let fixture = Fixture::new(replies("stage11-root-replacement")).await;
    let account = fixture.connected().await;
    let request = fixture.sync_request(&account);
    fixture
        .engine
        .start_synchronization(request.clone())
        .await
        .unwrap();
    fixture
        .engine
        .stop_synchronization(account.id.clone())
        .await
        .unwrap();
    fixture
        .engine
        .start_synchronization(request.clone())
        .await
        .unwrap();
    fixture
        .engine
        .stop_synchronization(account.id.clone())
        .await
        .unwrap();
    let retained = fixture.directory.join("retained-root");
    std::fs::write(request.local_root.join("retained"), b"preserved").unwrap();
    std::fs::rename(&request.local_root, &retained).unwrap();
    std::fs::create_dir(&request.local_root).unwrap();
    assert_eq!(
        fixture
            .engine
            .start_synchronization(request.clone())
            .await
            .unwrap_err()
            .kind,
        EngineErrorKind::Synchronization(crate::SynchronizationErrorKind::LocalRootIdentityChanged)
    );
    assert_eq!(
        std::fs::read(retained.join("retained")).unwrap(),
        b"preserved"
    );
    let mut changed = request;
    changed.local_root = fixture.directory.join("new-explicit-root");
    std::fs::create_dir(&changed.local_root).unwrap();
    changed.remote_root_id.0 = "new-remote-root".into();
    fixture.engine.start_synchronization(changed).await.unwrap();
    fixture
        .engine
        .stop_synchronization(account.id)
        .await
        .unwrap();
}

#[tokio::test]
async fn historical_inventory_without_root_proof_cannot_silently_bind_a_new_tree() {
    use crate::inventory::{models::*, Inventory, InventoryConfig};
    use crate::models::{Evidence, FileIdentity, Id, ItemId, Timestamp};
    let fixture = Fixture::new(replies("stage11-unbound-history")).await;
    let account = fixture.connected().await;
    let request = fixture.sync_request(&account);
    let inventory = Inventory::open(InventoryConfig {
        directory: synchronization::directory(&fixture.directory.join("accounts")),
        account_id: account.id.clone(),
    })
    .unwrap();
    let identity = FileIdentity {
        account_id: account.id.clone(),
        sync_root_id: synchronization::root_id(&request),
        item_id: Some(ItemId("historical".into())),
        remote_id: None,
        local_identity: Evidence::NotCollected,
    };
    let receipt = inventory.write(InventoryWrite {
        operation_id: Id("historical".into()),
        item_id: ItemId("historical".into()),
        identity,
        expected_revision: Some(0),
        effect: PersistedEffect::ItemRegistered {
            local_path: Some("retained".into()),
        },
        recorded_at: Timestamp { unix_millis: 0 },
    });
    assert_eq!(receipt.status, WriteStatus::Written);
    std::fs::write(
        request.local_root.join("retained"),
        b"unreviewed historical data",
    )
    .unwrap();
    assert_eq!(
        fixture
            .engine
            .start_synchronization(request.clone())
            .await
            .unwrap_err()
            .kind,
        EngineErrorKind::Synchronization(crate::SynchronizationErrorKind::LocalRootUnavailable)
    );
    assert_eq!(
        std::fs::read(request.local_root.join("retained")).unwrap(),
        b"unreviewed historical data"
    );
}

#[tokio::test]
async fn download_refreshes_both_sources_without_restarting_the_google_cursor() {
    super::harness::download_cursor_contract().await;
}

#[tokio::test]
#[ignore = "manual timing fixture for shared public account and Engine publications"]
async fn public_view_publication_cost() {
    use crate::{
        activity::{ActivityId, ActivityModule, ActivityReference},
        models::OperationAction,
        orchestrator::consolidation as c,
        sync_view::project_root,
    };
    use std::{hint::black_box, time::Instant};
    use synchronization::AccountSnapshot;
    let mut replies_a = replies("public-cost-a");
    replies_a.extend(replies("public-cost-b"));
    let fixture = Fixture::new(replies_a).await;
    let engine = &fixture.engine;
    let mut seeds = Vec::new();
    for n in 0..2 {
        let account = fixture.connected().await;
        let mut request = fixture.sync_request(&account);
        request.local_root = fixture.directory.join(format!("cost-scope-{n}"));
        std::fs::create_dir_all(&request.local_root).unwrap();
        engine.start_synchronization(request).await.unwrap();
        engine
            .stop_synchronization(account.id.clone())
            .await
            .unwrap();
        let inputs = engine.synchronization_snapshots().await;
        let mut root = (*inputs.accounts[&account.id].root).clone();
        root.lifecycle = c::Lifecycle::Active;
        root.state = c::FunctionalState::WorkPending;
        root.coordination = Some(c::Coordination {
            identity: ActivityReference {
                module: ActivityModule::Orchestrator,
                producer: root.session,
                session: root.session,
                account: account.id,
                root: Some(root.scope.root.clone()),
                id: ActivityId(5000),
            },
            correlation: None,
            phase: c::Phase::Execution,
            started: Instant::now(),
            ended: None,
            dispatch: Some(c::Dispatch {
                id: crate::models::Id("test-execution".into()),
                action: OperationAction::Download,
                item: crate::SynchronizationItem {
                    item_id: None,
                    local_path: None,
                    display_name: Some("measured.bin".into()),
                    remote_id: None,
                },
                kind: None,
                outcome: None,
                failure: None,
            }),
        });
        seeds.push(root);
    }
    const N: usize = 2048;
    for (mode, account_cursors, global_cursors, read) in [
        ("projection only", 0, 0, false),
        ("published without consumers", 0, 0, false),
        ("one account", 1, 0, true),
        ("one global", 0, 1, true),
        ("four account and four global", 4, 4, true),
        ("eight slow cursors", 4, 4, false),
    ] {
        let mut accounts: Vec<_> = (0..account_cursors)
            .map(|i| {
                engine
                    .subscribe_account_synchronization_view(&seeds[i % 2].scope.account)
                    .unwrap()
            })
            .collect();
        let mut global: Vec<_> = (0..global_cursors)
            .map(|_| engine.subscribe_synchronization_view())
            .collect();
        let mut times = Vec::new();
        for trial in 0..8 {
            let before = engine.synchronization_view().revision;
            let start = Instant::now();
            for i in 0..N {
                let seed = &mut seeds[i % 2];
                seed.revision += 1;
                if mode == "projection only" {
                    black_box(project_root(seed, None));
                } else {
                    engine.inner.views.publish(
                        AccountSnapshot {
                            root: Arc::new(seed.clone()),
                        },
                        false,
                    );
                    if read {
                        for (j, sub) in accounts.iter_mut().enumerate() {
                            if j % 2 == i % 2 {
                                black_box(sub.changed().await.unwrap());
                            }
                        }
                        for sub in &mut global {
                            black_box(sub.changed().await.unwrap());
                        }
                    }
                }
            }
            if trial > 0 {
                times.push(start.elapsed().as_nanos() / N as u128);
            }
            if mode != "projection only" {
                assert_eq!(engine.synchronization_view().revision - before, N as u64);
            }
            for sub in &mut global {
                assert_eq!(
                    sub.current().revision,
                    engine.synchronization_view().revision
                );
            }
        }
        times.sort_unstable();
        eprintln!(
            "{mode}: {} ns/update median ({}..{}, two accounts, seven trials)",
            times[3], times[0], times[6]
        );
    }
    // Measure cross-executor notification separately from the inline cursor reads above.
    let mut cursor = engine
        .subscribe_account_synchronization_view(&seeds[0].scope.account)
        .unwrap();
    let (received, mut acknowledgements) = tokio::sync::mpsc::channel(1);
    let reader = engine.runtime().spawn(async move {
        let mut latencies = Vec::new();
        for _ in 0..256 {
            let value = cursor.changed().await.unwrap();
            latencies.push(value.root.as_ref().unwrap().updated.elapsed().as_nanos());
            received.send(()).await.unwrap();
        }
        latencies.sort_unstable();
        latencies
    });
    for _ in 0..256 {
        seeds[0].revision += 1;
        seeds[0].at = Instant::now();
        engine.inner.views.publish(
            AccountSnapshot {
                root: Arc::new(seeds[0].clone()),
            },
            false,
        );
        acknowledgements.recv().await.unwrap();
    }
    let latency = reader.await.unwrap();
    eprintln!(
        "cross-executor publication latency: {} ns median, {} ns p95",
        latency[128], latency[243]
    );
}

#[tokio::test]
async fn startup_failure_details_are_account_scoped_and_clear_after_recovery() {
    let fixture = Fixture::new(replies("startup-diagnostic")).await;
    let account = fixture.connected().await;
    let mut request = fixture.sync_request(&account);
    let root = request.local_root.clone();
    request.local_root = root.join("missing-root");
    let error = fixture
        .engine
        .configure_synchronization(request.clone())
        .await
        .unwrap_err();
    let failures = fixture.engine.synchronization_failure_details(&account.id);
    assert_eq!(failures.len(), 1);
    assert!(failures[0].message.contains(&error.message));
    assert_eq!(
        failures[0].item.local_path.as_ref(),
        Some(&request.local_root)
    );
    assert!(fixture
        .engine
        .synchronization_failure_details(&AccountId("other".into()))
        .is_empty());
    request.local_root = root;
    fixture
        .engine
        .configure_synchronization(request)
        .await
        .unwrap();
    assert!(fixture
        .engine
        .synchronization_failure_details(&account.id)
        .is_empty());
    fixture
        .engine
        .stop_synchronization(account.id)
        .await
        .unwrap();
}

#[tokio::test]
async fn admitted_scope_restores_after_device_renumbering_without_replacing_inventory() {
    let fixture = Fixture::new(replies("device-renumbering")).await;
    let account = fixture.connected().await;
    let request = fixture.sync_request(&account);
    fixture
        .engine
        .configure_synchronization(request.clone())
        .await
        .unwrap();
    fixture
        .engine
        .stop_synchronization(account.id.clone())
        .await
        .unwrap();
    let directory = &fixture.engine.inner.synchronization_directory;
    let database = std::fs::read_dir(directory)
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .find(|path| path.extension().is_some_and(|ext| ext == "sqlite3"))
        .unwrap();
    let connection = rusqlite::Connection::open(database).unwrap();
    let (scope, text): (String, String) = connection
        .query_row(
            "SELECT sync_root_id, root_identity FROM inventory_scopes",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    let mut identity: crate::models::LocalIdentity = serde_json::from_str(&text).unwrap();
    identity.device_id ^= 128;
    connection.execute("UPDATE inventory_scopes SET root_identity=?1, remote_pass_completed=1 WHERE sync_root_id=?2", rusqlite::params![serde_json::to_string(&identity).unwrap(), scope]).unwrap();
    let before: i64 = connection
        .query_row("SELECT count(*) FROM inventory_items", [], |row| row.get(0))
        .unwrap();
    fixture
        .engine
        .configure_synchronization(request)
        .await
        .unwrap();
    assert!(fixture
        .engine
        .account_synchronization_view(&account.id)
        .unwrap()
        .root
        .is_some());
    assert!(fixture
        .engine
        .inner
        .synchronizations
        .lock()
        .await
        .contains_key(&account.id));
    assert!(fixture
        .engine
        .synchronization_failure_details(&account.id)
        .is_empty());
    let (after, complete): (String, bool) = connection
        .query_row(
            "SELECT root_identity, remote_pass_completed FROM inventory_scopes",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(after, text);
    assert!(complete);
    assert_eq!(
        connection
            .query_row("SELECT count(*) FROM inventory_items", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        before
    );
    fixture
        .engine
        .stop_synchronization(account.id.clone())
        .await
        .unwrap();
    connection
        .execute(
            "UPDATE inventory_scopes SET root_identity=?1",
            [serde_json::to_string(&identity).unwrap()],
        )
        .unwrap();
    let marker = fixture
        .directory
        .join("local-root/.drivesync")
        .join(format!("root-{scope}.json"));
    std::fs::rename(&marker, marker.with_extension("preserved")).unwrap();
    let request = fixture.sync_request(&account);
    assert!(fixture
        .engine
        .configure_synchronization(request)
        .await
        .is_err());
    let refused: String = connection
        .query_row("SELECT root_identity FROM inventory_scopes", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(refused, serde_json::to_string(&identity).unwrap());
    let failures = fixture.engine.synchronization_failure_details(&account.id);
    assert!(failures[0]
        .message
        .contains("Verify persistent root binding"));
}

#[tokio::test]
async fn personal_import_without_bootstrap_can_authorize_and_reauthorize_from_vault() {
    let mut f = Fixture::new(replies("personal-user")).await;
    let inner = Arc::get_mut(&mut f.engine.inner).unwrap();
    inner.oauth = None;
    let file = f.directory.join("personal.json");
    std::fs::write(&file, r#"{"installed":{"client_id":"personal-client","client_secret":"personal-secret","token_uri":"https://untrusted.invalid/"}}"#).unwrap();
    let begin = f
        .engine
        .begin_personal_google_sign_in(BeginGoogleSignInRequest::default(), file)
        .await
        .unwrap();
    assert!(begin
        .authorization_url
        .contains("client_id=personal-client"));
    let engine = f.engine.clone();
    let id = begin.connection_id.clone();
    let finish = tokio::spawn(async move {
        engine
            .finish_google_sign_in(FinishGoogleSignInRequest { connection_id: id })
            .await
    });
    Fixture::callback(&begin, None).await;
    let account = finish.await.unwrap().unwrap().account;
    {
        let requests = f.server.requests.lock().unwrap();
        let body = String::from_utf8_lossy(&requests[0].body);
        assert!(body.contains("client_id=personal-client"));
        assert!(body.contains("client_secret=personal-secret"));
    }
    let begin = f.begin(Some(account.id)).await;
    assert!(begin
        .authorization_url
        .contains("client_id=personal-client"));
    assert!(
        f.engine
            .cancel_google_sign_in(CancelGoogleSignInRequest {
                connection_id: begin.connection_id
            })
            .cancelled
    );
}

#[tokio::test]
async fn invalid_personal_import_and_browser_account_mismatch_create_no_account() {
    let f = Fixture::new(Vec::new()).await;
    let file = f.directory.join("invalid.json");
    std::fs::write(&file, r#"{"web":{"client_id":"private-value"}}"#).unwrap();
    let error = f
        .engine
        .begin_personal_google_sign_in(BeginGoogleSignInRequest::default(), file)
        .await
        .unwrap_err();
    assert_eq!(error.kind, EngineErrorKind::InvalidOAuthCredentials);
    assert!(!format!("{error:?}").contains("private-value"));
    let begin = f.begin(None).await;
    let url = reqwest::Url::parse(&begin.authorization_url).unwrap();
    let state = url
        .query_pairs()
        .find(|(key, _)| key == "state")
        .unwrap()
        .1
        .into_owned();
    let engine = f.engine.clone();
    let id = begin.connection_id.clone();
    let finish = tokio::spawn(async move {
        engine
            .finish_google_sign_in(FinishGoogleSignInRequest { connection_id: id })
            .await
    });
    Fixture::callback(
        &begin,
        Some(&format!("state={state}&error=client_user_mismatch")),
    )
    .await;
    assert_eq!(
        finish.await.unwrap().unwrap_err().kind,
        EngineErrorKind::OAuthAccountMismatch
    );
    assert!(f
        .engine
        .list_accounts(ListAccountsRequest { provider: None })
        .await
        .unwrap()
        .accounts
        .is_empty());
    assert!(f.server.requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn insufficient_drive_scope_does_not_persist_a_personal_account() {
    let f = Fixture::new(vec![Reply::json(200, r#"{"access_token":"synthetic-access","token_type":"Bearer","expires_in":3600,"refresh_token":"synthetic-refresh","scope":"openid email profile"}"#)]).await;
    let begin = f.begin(None).await;
    let engine = f.engine.clone();
    let id = begin.connection_id.clone();
    let finish = tokio::spawn(async move {
        engine
            .finish_google_sign_in(FinishGoogleSignInRequest { connection_id: id })
            .await
    });
    Fixture::callback(&begin, None).await;
    assert_eq!(
        finish.await.unwrap().unwrap_err().kind,
        EngineErrorKind::AuthorizationDenied
    );
    assert!(f
        .engine
        .list_accounts(ListAccountsRequest { provider: None })
        .await
        .unwrap()
        .accounts
        .is_empty());
}

#[tokio::test]
async fn disabled_drive_api_preserves_account_and_recovers_without_reauthorization() {
    for body in [
        r#"{"error":{"code":403,"message":"private-project","errors":[{"reason":"accessNotConfigured"}]}}"#,
        r#"{"error":{"code":403,"message":"private-project","details":[{"@type":"type.googleapis.com/google.rpc.ErrorInfo","reason":"SERVICE_DISABLED","metadata":{"consumer":"projects/123456","service":"drive.googleapis.com"}}]}}"#,
    ] {
        let mut sequence = replies("folder-user");
        sequence.push(Reply::json(403, body));
        sequence.push(Reply::json(200, r#"{"id":"root-id","name":"My Drive","mimeType":"application/vnd.google-apps.folder","trashed":false}"#));
        let f = Fixture::new(sequence).await;
        let account = f.sign_in().await;
        let failure = f
            .engine
            .remote_folder_root(account.id.clone())
            .await
            .unwrap_err();
        assert_eq!(
            failure.kind,
            EngineErrorKind::RemoteFolder(RemoteFolderErrorKind::ApiDisabled)
        );
        assert!(!failure.retryable);
        let expected = if body.contains("SERVICE_DISABLED") {
            "https://console.cloud.google.com/apis/library/drive.googleapis.com?project=123456"
        } else {
            "https://console.cloud.google.com/apis/library/drive.googleapis.com"
        };
        assert_eq!(
            failure.recovery_url.as_deref().map(|url| url.as_str()),
            Some(expected)
        );
        assert!(!format!("{failure:?}").contains("private-project"));
        assert_eq!(f.server.requests.lock().unwrap().len(), 3);
        let roster = f
            .engine
            .list_accounts(ListAccountsRequest { provider: None })
            .await
            .unwrap();
        assert_eq!(roster.accounts.as_slice(), std::slice::from_ref(&account));
        // Model the user enabling the API, then explicitly retrying the same read.
        let root = f.engine.remote_folder_root(account.id).await.unwrap();
        assert_eq!(root.id, "root-id");
        assert_eq!(f.server.requests.lock().unwrap().len(), 4);
    }
}

#[tokio::test]
async fn rejected_preconditions_are_waits_but_uncertain_and_failed_effects_keep_diagnostics() {
    use crate::{
        activity::{ActivityId, ActivityModule, ActivityReference},
        orchestrator::{consolidation as c, DispatchStatus},
    };
    let fixture = Fixture::new(replies("precondition-diagnostic")).await;
    let account = fixture.connected().await;
    fixture
        .engine
        .start_synchronization(fixture.sync_request(&account))
        .await
        .unwrap();
    fixture
        .engine
        .stop_synchronization(account.id.clone())
        .await
        .unwrap();
    let inputs = fixture.engine.synchronization_snapshots().await;
    let mut root = (*inputs.accounts[&account.id].root).clone();
    for (status, code, expected) in [
        (DispatchStatus::Skipped, "PreconditionFailed", 0),
        (DispatchStatus::Failed, "PreconditionFailed", 1),
        (DispatchStatus::Unconfirmed, "PreconditionFailed", 1),
        (DispatchStatus::Skipped, "Unavailable", 1),
    ] {
        root.revision += 1;
        root.results = Arc::from([c::Coordination {
            identity: ActivityReference {
                module: ActivityModule::Orchestrator, producer: root.session, session: root.session,
                account: account.id.clone(), root: Some(root.scope.root.clone()), id: ActivityId(999),
            },
            correlation: None, phase: c::Phase::Execution,
            started: std::time::Instant::now(), ended: Some(std::time::Instant::now()),
            dispatch: Some(c::Dispatch {
                id: crate::models::Id("diagnostic".into()), action: crate::models::OperationAction::ConfirmBaseline,
                item: crate::SynchronizationItem { item_id: None, local_path: Some("file".into()), display_name: None, remote_id: None },
                kind: None, outcome: Some(status),
                failure: Some(serde_json::from_value(serde_json::json!({ "code": code, "retryable": false, "message": "verification" })).unwrap()),
            }),
        }]);
        fixture.engine.inner.views.publish(
            synchronization::AccountSnapshot {
                root: Arc::new(root.clone()),
            },
            false,
        );
        assert_eq!(
            fixture
                .engine
                .synchronization_failure_details(&account.id)
                .len(),
            expected
        );
    }
}
