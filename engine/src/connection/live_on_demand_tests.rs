//! Opt-in acceptance on the authorized test account, confined to a newly created remote folder.
use super::*;
use crate::{
    models::{ContentAvailability, RemoteId},
    placeholder::Placeholder,
    sync_view::ItemState,
    StartSynchronizationRequest,
};
use std::path::PathBuf;

#[tokio::test]
#[ignore = "requires explicit isolated fixtures and the authorized real Google test account"]
async fn real_on_demand_materialization_and_runtime_policy() {
    assert_eq!(
        std::env::var("DRIVESYNC_ON_DEMAND_REAL_RUN").as_deref(),
        Ok("1")
    );
    let traditional = match std::env::var("DRIVESYNC_REAL_INITIAL_MODE").as_deref() {
        Ok("traditional") => true,
        Ok("on-demand") | Err(_) => false,
        _ => panic!("initial mode must be traditional or on-demand"),
    };
    let accounts = PathBuf::from(std::env::var_os("DRIVESYNC_REAL_ACCOUNTS_DIRECTORY").unwrap());
    let local = PathBuf::from(std::env::var_os("DRIVESYNC_ON_DEMAND_LOCAL_ROOT").unwrap());
    assert!(
        local.is_absolute()
            && local
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("DriveSync-on-demand-validation-")
    );
    assert!(!local.exists());
    let engine = Engine::open(EngineConfig {
        data_directory: accounts.clone(),
        application_id: std::env::var("DRIVESYNC_REAL_APPLICATION_ID").unwrap(),
        google_oauth_file: Some(
            std::env::var_os("DRIVESYNC_REAL_OAUTH_FILE")
                .unwrap()
                .into(),
        ),
    })
    .await
    .unwrap();
    let accounts_list = engine
        .list_accounts(ListAccountsRequest { provider: None })
        .await
        .unwrap();
    let matching: Vec<_> = accounts_list
        .accounts
        .iter()
        .filter(|a| a.email.as_deref() == Some("rtosta.coc@gmail.com"))
        .collect();
    assert_eq!(matching.len(), 1);
    let account = matching[0].id.clone();
    let authorization = engine
        .inner
        .accounts
        .acquire_session(AcquireSessionRequest {
            account_id: account.clone(),
        })
        .await
        .expect("real test account must authorize before creating any fixture");
    let session = authorization.session.google();
    let about = engine
        .inner
        .client
        .about_get(
            session,
            AboutOptions {
                fields: Some(FieldMask("user(emailAddress),exportFormats".into())),
            },
        )
        .await
        .unwrap();
    assert_eq!(
        about.user.and_then(|user| user.email_address).as_deref(),
        Some("rtosta.coc@gmail.com")
    );
    let root = engine
        .inner
        .client
        .files_create(
            session,
            GoogleFileWrite {
                name: GooglePatch::Set(local.file_name().unwrap().to_str().unwrap().into()),
                mime_type: GooglePatch::Set(MimeType("application/vnd.google-apps.folder".into())),
                parents: GooglePatch::Set(vec![FileId("root".into())]),
                ..Default::default()
            },
            FileCreateOptions {
                fields: Some(FieldMask("id,name".into())),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let root = root.id.unwrap();
    std::fs::write(
        accounts.parent().unwrap().join("remote-fixture-id.txt"),
        &root.0,
    )
    .unwrap();
    std::fs::create_dir(&local).unwrap();
    async fn seed(
        engine: &Engine,
        session: &GoogleSession,
        parent: &FileId,
        name: &str,
        bytes: &[u8],
    ) -> FileId {
        let upload = engine
            .inner
            .client
            .start_resumable_create(
                session,
                GoogleFileWrite {
                    name: GooglePatch::Set(name.into()),
                    parents: GooglePatch::Set(vec![parent.clone()]),
                    mime_type: GooglePatch::Set(MimeType("application/octet-stream".into())),
                    ..Default::default()
                },
                FileCreateOptions {
                    fields: Some(FieldMask("id,size,sha256Checksum".into())),
                    ..Default::default()
                },
                Some(bytes.len() as u64),
            )
            .await
            .unwrap();
        let complete = engine
            .inner
            .client
            .upload_chunk(
                session,
                &upload,
                GoogleUploadChunk {
                    start: 0,
                    bytes: bytes.to_vec(),
                    total_bytes: Some(bytes.len() as u64),
                },
            )
            .await
            .unwrap();
        match complete {
            GoogleUploadProgress::Complete { file } => file.id.unwrap(),
            _ => panic!("fixture upload was not completed"),
        }
    }
    let first = seed(
        &engine,
        session,
        &root,
        "first.bin",
        b"real on-demand fixture\n",
    )
    .await;
    seed(
        &engine,
        session,
        &root,
        "second.bin",
        b"automatic materialization fixture\n",
    )
    .await;
    engine
        .start_synchronization(StartSynchronizationRequest {
            max_concurrent_operations: std::num::NonZeroUsize::new(4).unwrap(),
            on_demand: !traditional,
            account_id: account.clone(),
            local_root: local.clone(),
            remote_root_id: RemoteId(root.0.clone()),
        })
        .await
        .unwrap();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(180);
    loop {
        if let Some(catalog) = engine
            .item_synchronization_states(account.clone())
            .await
            .unwrap()
        {
            if catalog.items.len() == 2
                && catalog.items.iter().all(|item| {
                    item.state == ItemState::Synchronized
                        && item.availability
                            == if traditional {
                                ContentAvailability::Local
                            } else {
                                ContentAvailability::RemoteOnly
                            }
                })
            {
                break;
            }
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "real placeholder convergence deadline"
        );
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
    if traditional {
        assert_eq!(
            std::fs::read(local.join("first.bin")).unwrap(),
            b"real on-demand fixture\n"
        );
        assert!(!local.join("first.bin.dsync").exists());
    } else {
        assert!(!local.join("first.bin").exists());
        let descriptor =
            Placeholder::decode(&std::fs::read(local.join("first.bin.dsync")).unwrap()).unwrap();
        assert_eq!(descriptor.identity().remote_id.0, first.0);
        let target = tokio::time::timeout_at(
            deadline,
            engine.materialize_path(local.join("first.bin.dsync")),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(std::fs::read(target).unwrap(), b"real on-demand fixture\n");
        assert!(!local.join("first.bin.dsync").exists());
    }
    engine.set_on_demand(account.clone(), false).await.unwrap();
    while !local.join("second.bin").exists() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "automatic real materialization deadline"
        );
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
    assert_eq!(
        std::fs::read(local.join("second.bin")).unwrap(),
        b"automatic materialization fixture\n"
    );
    engine.set_on_demand(account.clone(), true).await.unwrap();
    assert_eq!(
        std::fs::read(local.join("first.bin")).unwrap(),
        b"real on-demand fixture\n"
    );
    engine.stop_synchronization(account).await.unwrap();
    engine
        .inner
        .client
        .files_update(
            session,
            &root,
            GoogleFileWrite {
                trashed: GooglePatch::Set(true),
                ..Default::default()
            },
            FileUpdateOptions::default(),
        )
        .await
        .unwrap();
}
