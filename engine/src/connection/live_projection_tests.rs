//! Opt-in mixed projection validation, restricted to an explicitly isolated real test scope.
use super::*;
use crate::{
    inventory::{models::*, Inventory, InventoryConfig},
    models::*,
    synchronization::*,
};
use sha2::{Digest, Sha256};
use std::{
    os::unix::{
        ffi::{OsStrExt, OsStringExt},
        fs::{symlink, MetadataExt, PermissionsExt},
    },
    path::PathBuf,
};
fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("explicit fixture required: {name}"))
}
#[tokio::test]
#[ignore = "requires the authorized real test account and an explicitly isolated projection fixture"]
async fn real_workspace_projection_mixed_scope_and_restart() {
    let phase = env("DRIVESYNC_STAGE9_PHASE");
    assert!(matches!(
        phase.as_str(),
        "sync" | "resume" | "verify" | "rename" | "move" | "edit" | "replace"
    ));
    let local = PathBuf::from(env("DRIVESYNC_STAGE9_LOCAL_ROOT"));
    assert!(
        local.is_absolute()
            && local
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("DriveSync-stage9-validation-")
    );
    let accounts = PathBuf::from(env("DRIVESYNC_REAL_ACCOUNTS_DIRECTORY"));
    let engine = Engine::open(EngineConfig {
        data_directory: accounts.clone(),
        application_id: "com.rtosta.DriveSync.Devel".into(),
        google_oauth_file: Some(env("DRIVESYNC_REAL_OAUTH_FILE").into()),
    })
    .await
    .unwrap();
    let available = engine
        .list_accounts(ListAccountsRequest { provider: None })
        .await
        .unwrap();
    let matching: Vec<_> = available
        .accounts
        .iter()
        .filter(|a| a.email.as_deref() == Some("rtosta.coc@gmail.com"))
        .collect();
    assert_eq!(matching.len(), 1);
    let account = matching[0].id.clone();
    let remote_root = std::env::var("DRIVESYNC_STAGE9_REMOTE_ROOT").ok();
    let acquired = engine
        .inner
        .accounts
        .acquire_session(AcquireSessionRequest {
            account_id: account.clone(),
        })
        .await
        .unwrap();
    let session = acquired.session.google();
    let remote = if let Some(id) = remote_root {
        RemoteId(id)
    } else {
        assert_eq!(phase, "sync");
        assert!(!local.exists());
        let root = engine
            .inner
            .client
            .files_create(
                session,
                GoogleFileWrite {
                    name: GooglePatch::Set(local.file_name().unwrap().to_str().unwrap().into()),
                    mime_type: GooglePatch::Set(MimeType(
                        "application/vnd.google-apps.folder".into(),
                    )),
                    ..Default::default()
                },
                FileCreateOptions::default(),
            )
            .await
            .unwrap();
        RemoteId(root.id.unwrap().0)
    };
    println!("remote fixture root {}", remote.0);
    let root = engine
        .inner
        .client
        .files_get(
            session,
            &FileId(remote.0.clone()),
            FileGetOptions::default(),
        )
        .await
        .unwrap();
    assert!(root
        .name
        .unwrap()
        .starts_with("DriveSync-stage9-validation-"));
    if phase == "sync" {
        std::fs::create_dir(&local).unwrap();
        std::fs::write(local.join("local-good.bin"), b"stage9 supported binary\n").unwrap();
        symlink("local-good.bin", local.join("ignored-link")).unwrap();
        std::fs::write(
            local.join(std::ffi::OsString::from_vec(vec![0xff])),
            b"non UTF-8 name",
        )
        .unwrap();
        assert!(std::process::Command::new("mkfifo")
            .arg(local.join("ignored-fifo"))
            .status()
            .unwrap()
            .success());
        for (name, mime) in [
            ("Report", "application/vnd.google-apps.document"),
            ("Folder", "application/vnd.google-apps.folder"),
            ("bad/name", "application/octet-stream"),
            ("duplicate.bin", "application/octet-stream"),
            ("duplicate.bin", "application/octet-stream"),
            ("Collision", "application/vnd.google-apps.document"),
            ("Collision.dsgdoc", "application/octet-stream"),
        ] {
            let file = engine
                .inner
                .client
                .files_create(
                    session,
                    GoogleFileWrite {
                        name: GooglePatch::Set(name.into()),
                        mime_type: GooglePatch::Set(MimeType(mime.into())),
                        parents: GooglePatch::Set(vec![FileId(remote.0.clone())]),
                        ..Default::default()
                    },
                    FileCreateOptions::default(),
                )
                .await
                .unwrap();
            if name == "Folder" {
                engine
                    .inner
                    .client
                    .files_create(
                        session,
                        GoogleFileWrite {
                            name: GooglePatch::Set("Inside".into()),
                            mime_type: GooglePatch::Set(MimeType(
                                "application/vnd.google-apps.spreadsheet".into(),
                            )),
                            parents: GooglePatch::Set(vec![file.id.unwrap()]),
                            ..Default::default()
                        },
                        FileCreateOptions::default(),
                    )
                    .await
                    .unwrap();
            }
        }
    }
    let mut hash = Sha256::new();
    for bytes in [
        account.0.as_bytes(),
        remote.0.as_bytes(),
        local.as_os_str().as_bytes(),
    ] {
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    }
    let inventory = Inventory::open(InventoryConfig {
        directory: synchronization::directory(&accounts),
        account_id: account.clone(),
    })
    .unwrap();
    let query = InventoryScopeQuery {
        account_id: account.clone(),
        sync_root_id: SyncRootId(format!("{:x}", hash.finalize())),
    };
    let before = inventory.enumerate(query.clone()).unwrap();
    let doc = before.iter().find(|r| {
        r.baseline.projection == Some(ProjectionKind::GoogleWorkspaceShortcut)
            && r.local_path.as_ref().is_some_and(|p| {
                matches!(
                    p.file_name().and_then(|n| n.to_str()),
                    Some("Report.dsgdoc" | "Renamed.dsgdoc")
                )
            })
    });
    let inode = doc.map(|d| {
        std::fs::metadata(local.join(d.local_path.as_ref().unwrap()))
            .unwrap()
            .ino()
    });
    if phase == "rename" {
        let d = doc.unwrap();
        engine
            .inner
            .client
            .files_update(
                session,
                &FileId(d.identity.remote_id.as_ref().unwrap().0.clone()),
                GoogleFileWrite {
                    name: GooglePatch::Set("Renamed".into()),
                    ..Default::default()
                },
                FileUpdateOptions::default(),
            )
            .await
            .unwrap();
    }
    let hostile = b"<script>throw new Error('local replacement')</script>\n";
    if phase == "move" {
        let d = doc.unwrap();
        let folder = before
            .iter()
            .find(|r| r.local_path.as_deref() == Some(std::path::Path::new("Folder")))
            .unwrap();
        engine
            .inner
            .client
            .files_update(
                session,
                &FileId(d.identity.remote_id.as_ref().unwrap().0.clone()),
                GoogleFileWrite::default(),
                FileUpdateOptions {
                    add_parents: Some(vec![FileId(
                        folder.identity.remote_id.as_ref().unwrap().0.clone(),
                    )]),
                    remove_parents: Some(vec![FileId(remote.0.clone())]),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
    }
    if matches!(phase.as_str(), "edit" | "replace") {
        let path = local.join(doc.unwrap().local_path.as_ref().unwrap());
        if phase == "edit" {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
            std::fs::write(path, hostile).unwrap();
        } else {
            let replacement = path.with_extension("fixture");
            std::fs::write(&replacement, hostile).unwrap();
            std::fs::rename(replacement, path).unwrap();
        }
    }
    engine
        .start_synchronization(StartSynchronizationRequest {
            max_concurrent_operations: std::num::NonZeroUsize::MIN,
            on_demand: false,
            account_id: account.clone(),
            local_root: local.clone(),
            remote_root_id: remote.clone(),
        })
        .await
        .unwrap();
    for _ in 0..60 {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        let rows = inventory.enumerate(query.clone()).unwrap();
        if rows.len() == 4
            && rows
                .iter()
                .all(|r| r.baseline.state == BaselineState::Synced)
            && (phase != "rename" || local.join("Renamed.dsgdoc").exists())
            && (phase != "move" || local.join("Folder/Renamed.dsgdoc").exists())
        {
            break;
        }
    }
    tokio::time::sleep(std::time::Duration::from_secs(8)).await;
    let status = engine
        .synchronization_status(account.clone())
        .await
        .unwrap();
    println!(
        "mixed scope status {:?}, issue {:?}",
        status.state, status.issue
    );
    engine.stop_synchronization(account).await.unwrap();
    let rows = inventory.enumerate(query).unwrap();

    assert_eq!(rows.len(), 4);
    assert!(rows
        .iter()
        .all(|r| r.baseline.state == BaselineState::Synced));
    assert_eq!(
        rows.iter()
            .filter(|r| r.baseline.projection == Some(ProjectionKind::GoogleWorkspaceShortcut))
            .count(),
        2
    );
    assert!(!local.join("Collision.dsgdoc").exists());
    assert!(!local.join("duplicate.bin").exists());
    assert!(local.join("ignored-link").is_symlink());
    for row in rows
        .iter()
        .filter(|r| r.baseline.projection == Some(ProjectionKind::GoogleWorkspaceShortcut))
    {
        let path = local.join(row.local_path.as_ref().unwrap());
        let tampered = matches!(phase.as_str(), "edit" | "replace")
            && doc.is_some_and(|d| d.identity.item_id == row.identity.item_id);
        if tampered {
            assert_eq!(std::fs::read(path).unwrap(), hostile);
        } else {
            assert_eq!(
                std::fs::read(&path).unwrap(),
                crate::providers::google::workspace::reference(
                    &row.identity,
                    match &row.baseline.remote.as_ref().unwrap().mime_type {
                        Evidence::Known(mime) => mime,
                        _ => panic!("native MIME is required"),
                    }
                )
                .unwrap()
                .encode()
                .unwrap()
            );
            assert_eq!(std::fs::metadata(path).unwrap().mode() & 0o777, 0o444);
        }
        let source = engine
            .inner
            .client
            .files_get(
                session,
                &FileId(row.identity.remote_id.as_ref().unwrap().0.clone()),
                FileGetOptions {
                    fields: Some(FieldMask("id,mimeType,version".into())),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        if tampered {
            let original = doc.unwrap();
            assert_eq!(
                row, original,
                "local tampering must leave the affected baseline intact"
            );
            let old = original.baseline.remote.as_ref().unwrap();
            assert_eq!(
                source
                    .version
                    .map(|v| Evidence::Known(v.parse::<u64>().unwrap())),
                Some(old.version.clone())
            );
        }
        assert!(matches!(
            crate::providers::kind(&source.mime_type.unwrap().0),
            crate::providers::RemoteKind::Workspace
        ));
    }
    if phase == "verify" {
        assert_eq!(before, rows, "restart must not replay confirmed effects");
    }
    if matches!(phase.as_str(), "rename" | "move") {
        let old = doc.unwrap();
        let new = rows
            .iter()
            .find(|r| r.identity.item_id == old.identity.item_id)
            .unwrap();
        assert_eq!(new.identity.remote_id, old.identity.remote_id);
        assert_eq!(
            std::fs::metadata(local.join(new.local_path.as_ref().unwrap()))
                .unwrap()
                .ino(),
            inode.unwrap()
        );
    }
    println!("{phase}: four supported items converged; incompatible names, collisions and special files isolated");
}
