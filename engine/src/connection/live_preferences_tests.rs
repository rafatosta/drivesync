//! Opt-in real-account policy acceptance restricted to one fresh remote folder and local root.
use super::*;
use crate::{
    models::RemoteId, DeletionRequest, StartSynchronizationRequest,
    SynchronizationDirection as Direction, SynchronizationPreferences as Policy,
};
use std::{path::PathBuf, time::Duration};

async fn settled(engine: &Engine, account: &AccountId) {
    tokio::time::timeout(Duration::from_secs(90), async {
        loop {
            if engine
                .account_synchronization_view(account)
                .and_then(|view| view.root.clone())
                .is_some_and(|root| {
                    root.state.convergence == crate::sync_view::Convergence::Confirmed
                })
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await
    .expect("real account policy convergence");
}
async fn proposal(engine: &Engine, account: &AccountId) -> DeletionRequest {
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let mut proposals = engine.pending_deletions(account.clone()).await.unwrap();
            if proposals.len() == 1 {
                return proposals.remove(0);
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await
    .expect("real deletion confirmation")
}
async fn children(engine: &Engine, session: &GoogleSession, root: &FileId) -> Vec<GoogleFile> {
    engine
        .inner
        .client
        .files_list(
            session,
            FileListOptions {
                q: Some(format!("'{}' in parents and trashed = false", root.0)),
                fields: Some(FieldMask("files(id,name),nextPageToken".into())),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .files
}

#[tokio::test]
#[ignore = "requires explicit isolated fixtures and authorized real test account"]
async fn real_account_policy_consent_and_one_way_directions() {
    assert_eq!(
        std::env::var("DRIVESYNC_POLICY_REAL_RUN").as_deref(),
        Ok("1")
    );
    let local = PathBuf::from(std::env::var_os("DRIVESYNC_POLICY_LOCAL_ROOT").unwrap());
    assert!(
        local.is_absolute()
            && local
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("DriveSync-policy-validation-")
            && !local.exists()
    );
    let engine = Engine::open(EngineConfig {
        data_directory: std::env::var_os("DRIVESYNC_REAL_ACCOUNTS_DIRECTORY")
            .unwrap()
            .into(),
        application_id: std::env::var("DRIVESYNC_REAL_APPLICATION_ID").unwrap(),
        google_oauth_file: Some(
            std::env::var_os("DRIVESYNC_REAL_OAUTH_FILE")
                .unwrap()
                .into(),
        ),
    })
    .await
    .unwrap();
    let accounts = engine
        .list_accounts(ListAccountsRequest { provider: None })
        .await
        .unwrap();
    let matching: Vec<_> = accounts
        .accounts
        .iter()
        .filter(|account| account.email.as_deref() == Some("rtosta.coc@gmail.com"))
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
        .unwrap();
    let session = authorization.session.google();
    let about = engine
        .inner
        .client
        .about_get(
            session,
            AboutOptions {
                fields: Some(FieldMask("user(emailAddress)".into())),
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
                fields: Some(FieldMask("id".into())),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .id
        .unwrap();
    std::fs::write(
        local.parent().unwrap().join("remote-fixture-id.txt"),
        &root.0,
    )
    .unwrap();
    std::fs::create_dir(&local).unwrap();
    std::fs::write(local.join("consent.txt"), b"real consent recovery copy\n").unwrap();
    let request = StartSynchronizationRequest {
        account_id: account.clone(),
        local_root: local.clone(),
        remote_root_id: RemoteId(root.0.clone()),
        on_demand: false,
        max_concurrent_operations: std::num::NonZeroUsize::new(2).unwrap(),
    };
    engine
        .configure_synchronization(request.clone())
        .await
        .unwrap();
    settled(&engine, &account).await;
    let entries = children(&engine, session, &root).await;
    let file = entries
        .iter()
        .find(|entry| entry.name.as_deref() == Some("consent.txt"))
        .unwrap()
        .id
        .clone()
        .unwrap();
    engine
        .inner
        .client
        .files_update(
            session,
            &file,
            GoogleFileWrite {
                trashed: GooglePatch::Set(true),
                ..Default::default()
            },
            FileUpdateOptions::default(),
        )
        .await
        .unwrap();
    let first = proposal(&engine, &account).await;
    assert_eq!(
        std::fs::read(local.join("consent.txt")).unwrap(),
        b"real consent recovery copy\n"
    );
    assert!(engine
        .answer_deletions(account.clone(), vec![first.id.clone()], false)
        .await
        .unwrap());
    settled(&engine, &account).await;
    assert!(local.join("consent.txt").exists());
    engine.stop_synchronization(account.clone()).await.unwrap();
    engine
        .configure_synchronization(request.clone())
        .await
        .unwrap();
    settled(&engine, &account).await;
    assert!(engine
        .pending_deletions(account.clone())
        .await
        .unwrap()
        .is_empty());
    engine
        .inner
        .client
        .files_update(
            session,
            &file,
            GoogleFileWrite {
                trashed: GooglePatch::Set(true),
                ..Default::default()
            },
            FileUpdateOptions::default(),
        )
        .await
        .unwrap();
    let next = proposal(&engine, &account).await;
    assert_ne!(first.id, next.id);
    assert!(!engine
        .answer_deletions(account.clone(), vec![first.id], true)
        .await
        .unwrap());
    assert!(engine
        .answer_deletions(account.clone(), vec![next.id], true)
        .await
        .unwrap());
    tokio::time::timeout(Duration::from_secs(60), async {
        while local.join("consent.txt").exists() {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await
    .unwrap();
    settled(&engine, &account).await;
    println!("REAL POLICY: default confirmation, No preservation, stale rejection and Yes deletion verified");

    engine
        .configure_synchronization_with_preferences(
            request.clone(),
            Policy {
                direction: Direction::UploadOnly,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let remote = engine
        .inner
        .client
        .files_create(
            session,
            GoogleFileWrite {
                name: GooglePatch::Set("remote-only.txt".into()),
                parents: GooglePatch::Set(vec![root.clone()]),
                mime_type: GooglePatch::Set(MimeType("application/octet-stream".into())),
                ..Default::default()
            },
            FileCreateOptions {
                fields: Some(FieldMask("id".into())),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .id
        .unwrap();
    super::live_continuous_tests::remote_edit(
        &engine,
        &account,
        &RemoteId(remote.0.clone()),
        b"download direction\n",
    )
    .await;
    std::fs::write(local.join("sent.txt"), b"upload direction\n").unwrap();
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            if children(&engine, session, &root)
                .await
                .iter()
                .any(|entry| entry.name.as_deref() == Some("sent.txt"))
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    })
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_secs(16)).await;
    assert!(!local.join("remote-only.txt").exists());
    settled(&engine, &account).await;
    engine
        .configure_synchronization_with_preferences(
            request,
            Policy {
                direction: Direction::DownloadOnly,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(60), async {
        while !local.join("remote-only.txt").exists() {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        std::fs::read(local.join("remote-only.txt")).unwrap(),
        b"download direction\n"
    );
    std::fs::write(local.join("not-uploaded.txt"), b"destination only\n").unwrap();
    tokio::time::sleep(Duration::from_secs(4)).await;
    settled(&engine, &account).await;
    assert!(!children(&engine, session, &root)
        .await
        .iter()
        .any(|entry| entry.name.as_deref() == Some("not-uploaded.txt")));
    println!("REAL POLICY: upload-only and download-only verified without copying destination-only files back");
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
    println!("REAL POLICY: isolated remote fixture moved to recoverable trash");
}

/// External fixture actions are supplied by the host driver; this sandbox can see only the grant.
async fn portal_scope_absence(restore: bool) {
    use std::collections::BTreeMap;
    assert_eq!(
        std::env::var("DRIVESYNC_SCOPE_ABSENCE_REAL_RUN").as_deref(),
        Ok("1")
    );
    let local = PathBuf::from(std::env::var_os("DRIVESYNC_POLICY_LOCAL_ROOT").unwrap());
    let state = PathBuf::from(std::env::var_os("DRIVESYNC_SCOPE_TEST_STATE").unwrap());
    assert!(
        local.starts_with("/run/flatpak/doc")
            && local
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("DriveSync-policy-validation-")
    );
    assert!(std::fs::read_dir(&local).unwrap().next().is_none());
    let system_trash = PathBuf::from(std::env::var_os("HOME").unwrap()).join(".local/share/Trash");
    assert!(
        std::fs::read_dir(system_trash).is_err(),
        "this acceptance must not have host trash access"
    );
    let engine = Engine::open(EngineConfig {
        data_directory: std::env::var_os("DRIVESYNC_REAL_ACCOUNTS_DIRECTORY")
            .unwrap()
            .into(),
        application_id: std::env::var("DRIVESYNC_REAL_APPLICATION_ID").unwrap(),
        google_oauth_file: Some(
            std::env::var_os("DRIVESYNC_REAL_OAUTH_FILE")
                .unwrap()
                .into(),
        ),
    })
    .await
    .unwrap();
    let accounts = engine
        .list_accounts(ListAccountsRequest { provider: None })
        .await
        .unwrap();
    let matching: Vec<_> = accounts
        .accounts
        .iter()
        .filter(|account| account.email.as_deref() == Some("rtosta.coc@gmail.com"))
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
        .unwrap();
    let session = authorization.session.google();
    let about = engine
        .inner
        .client
        .about_get(
            session,
            AboutOptions {
                fields: Some(FieldMask("user(emailAddress)".into())),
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
                fields: Some(FieldMask("id".into())),
                ..Default::default()
            },
        )
        .await
        .unwrap()
        .id
        .unwrap();
    std::fs::write(state.with_file_name("remote-fixture-id.txt"), &root.0).unwrap();
    for name in ["trash.txt", "outside.txt"] {
        std::fs::write(local.join(name), format!("scope fixture {name}\n")).unwrap();
    }
    std::fs::create_dir_all(local.join("tree/nested")).unwrap();
    std::fs::write(
        local.join("tree/nested/child.txt"),
        b"retained outside tree\n",
    )
    .unwrap();
    assert!(
        crate::models::birth_ns(&std::fs::metadata(local.join("outside.txt")).unwrap()).is_none(),
        "document FUSE must supply this acceptance's identities"
    );
    let request = StartSynchronizationRequest {
        account_id: account.clone(),
        local_root: local.clone(),
        remote_root_id: RemoteId(root.0.clone()),
        on_demand: false,
        max_concurrent_operations: std::num::NonZeroUsize::new(2).unwrap(),
    };
    engine
        .configure_synchronization(request.clone())
        .await
        .unwrap();
    settled(&engine, &account).await;
    let mut ids = BTreeMap::<String, FileId>::new();
    for file in children(&engine, session, &root).await {
        ids.insert(file.name.unwrap(), file.id.unwrap());
    }
    let tree = ids["tree"].clone();
    let nested = children(&engine, session, &tree)
        .await
        .into_iter()
        .find(|file| file.name.as_deref() == Some("nested"))
        .unwrap()
        .id
        .unwrap();
    let child = children(&engine, session, &nested)
        .await
        .into_iter()
        .find(|file| file.name.as_deref() == Some("child.txt"))
        .unwrap()
        .id
        .unwrap();
    ids.insert("tree/nested".into(), nested);
    ids.insert("tree/nested/child.txt".into(), child);
    for phase in ["trash.txt", "outside.txt", "tree"] {
        std::fs::write(&state, format!("ready:{}", phase)).unwrap();
        let mut approved = 0;
        tokio::time::timeout(Duration::from_secs(120), async {
            loop {
                let pending = engine.pending_deletions(account.clone()).await.unwrap();
                if !pending.is_empty() {
                    for entry in &pending {
                        let path = entry.path.to_str().unwrap();
                        assert!(path == phase || (phase == "tree" && path.starts_with("tree/")));
                        assert_eq!(entry.target, crate::DeletionTarget::Remote);
                        let remote = engine
                            .inner
                            .client
                            .files_get(
                                session,
                                &ids[path],
                                FileGetOptions {
                                    fields: Some(FieldMask("id,trashed".into())),
                                    ..Default::default()
                                },
                            )
                            .await
                            .unwrap();
                        assert_eq!(remote.trashed, Some(false), "no remote deletion before Yes");
                    }
                    let displayed = pending
                        .into_iter()
                        .map(|entry| entry.id)
                        .collect::<Vec<_>>();
                    approved += displayed.len();
                    assert!(engine
                        .answer_deletions(account.clone(), displayed, !restore)
                        .await
                        .unwrap());
                }
                if approved > 0
                    && engine
                        .account_synchronization_view(&account)
                        .and_then(|view| view.root.clone())
                        .is_some_and(|root| {
                            root.state.convergence == crate::sync_view::Convergence::Confirmed
                        })
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        })
        .await
        .expect("portal absence to confirm without desktop trash evidence");
        for (path, id) in &ids {
            if path == phase || (phase == "tree" && path.starts_with("tree/")) {
                let remote = engine
                    .inner
                    .client
                    .files_get(
                        session,
                        id,
                        FileGetOptions {
                            fields: Some(FieldMask("id,trashed".into())),
                            ..Default::default()
                        },
                    )
                    .await
                    .unwrap();
                assert_eq!(remote.trashed, Some(!restore));
                if restore {
                    assert!(local.join(path).exists());
                }
            }
        }
        println!(
            "PORTAL SCOPE: {phase} completed after {}",
            if restore {
                "No: replicas restored without downloading placeholder content"
            } else {
                "Yes: provider trash confirmed"
            }
        );
    }
    if restore {
        engine
            .inner
            .client
            .files_update(
                session,
                &tree,
                GoogleFileWrite {
                    trashed: GooglePatch::Set(true),
                    ..Default::default()
                },
                FileUpdateOptions::default(),
            )
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(120), async {
            loop {
                let pending = engine.pending_deletions(account.clone()).await.unwrap();
                if !pending.is_empty() {
                    assert!(pending
                        .iter()
                        .all(|e| e.target == crate::DeletionTarget::Computer
                            && e.path.starts_with("tree")));
                    engine
                        .answer_deletions(
                            account.clone(),
                            pending.into_iter().map(|e| e.id).collect(),
                            false,
                        )
                        .await
                        .unwrap();
                }
                let restored = engine
                    .inner
                    .client
                    .files_get(
                        session,
                        &tree,
                        FileGetOptions {
                            fields: Some(FieldMask("id,trashed".into())),
                            ..Default::default()
                        },
                    )
                    .await
                    .unwrap()
                    .trashed
                    == Some(false);
                if restored
                    && engine
                        .account_synchronization_view(&account)
                        .and_then(|v| v.root.clone())
                        .is_some_and(|r| {
                            r.state.convergence == crate::sync_view::Convergence::Confirmed
                        })
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        })
        .await
        .expect("provider tree refusal to restore original identities");
        for (path, id) in &ids {
            let remote = engine
                .inner
                .client
                .files_get(
                    session,
                    id,
                    FileGetOptions {
                        fields: Some(FieldMask("id,trashed".into())),
                        ..Default::default()
                    },
                )
                .await
                .unwrap();
            assert_eq!(remote.trashed, Some(false));
            assert!(local.join(path).exists());
        }
        println!(
            "PORTAL NO: provider tree and placeholders restored with original remote identities"
        );
    }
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
    std::fs::write(&state, "done").unwrap();
    println!("PORTAL SCOPE: isolated remote folder moved to recoverable provider trash");
}

#[tokio::test]
#[ignore = "requires isolated portal grant, host fixture driver and authorized test account"]
async fn real_portal_scope_absence_propagates_without_system_trash() {
    portal_scope_absence(false).await;
}

#[tokio::test]
#[ignore = "requires isolated portal grant, host fixture driver and authorized test account"]
async fn real_portal_refused_deletions_restore_both_replicas() {
    portal_scope_absence(true).await;
}
