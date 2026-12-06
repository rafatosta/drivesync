//! Native-document acceptance uses the real Engine and independent material/identity oracles.
use super::super::*;
use crate::placeholder::{ContentSource, Placeholder};
const DOC: &str = "application/vnd.google-apps.document";
const TYPES: [(&str, &str); 5] = [
    (DOC, "dsgdoc"),
    ("application/vnd.google-apps.spreadsheet", "dsgsheet"),
    ("application/vnd.google-apps.presentation", "dsgslides"),
    ("application/vnd.google-apps.form", "dsgform"),
    ("application/vnd.google-apps.drawing", "dsgdraw"),
];

#[tokio::test]
async fn nat01_all_native_types_and_real_html_in_both_modes_suite_regular() {
    for mode in [Mode::Plain, Mode::OnDemand] {
        for n in [1, 2, 4] {
            let mut seed = Seed::new().remote_file("genuine.html", b"<html>real content</html>");
            for (i, (mime, _)) in TYPES.iter().enumerate() {
                seed = seed.native_file(&format!("doc{i}.txt"), mime);
            }
            let h = Scenario::new("nat01-types")
                .with_timeout(std::time::Duration::from_secs(30))
                .concurrency(n)
                .account("a", seed)
                .launch(mode)
                .await;
            h.converge("a").await;
            for (i, (mime, suffix)) in TYPES.iter().enumerate() {
                let descriptor =
                    Placeholder::decode(&h.local("a").read(&format!("doc{i}.txt.{suffix}")))
                        .unwrap();
                assert_eq!(
                    descriptor.identity().remote_id.0,
                    h.remote_id("a", &format!("doc{i}.txt"))
                );
                assert_eq!(
                    descriptor.source(),
                    &ContentSource::OpenRemote {
                        mime_type: (*mime).into()
                    }
                );
            }
            if matches!(mode, Mode::Plain) {
                assert_eq!(
                    h.local("a").read("genuine.html"),
                    b"<html>real content</html>"
                );
            }
            assert!(h
                .sim
                .log()
                .iter()
                .all(|entry| entry.endpoint != Endpoint::UploadStart
                    && entry.endpoint != Endpoint::UploadChunk));
            h.finish().await;
        }
    }
}

#[tokio::test]
async fn nat02_native_activation_is_scoped_and_never_transfers_suite_regular() {
    let mut h = Scenario::new("nat02-open")
        .with_timeout(std::time::Duration::from_secs(30))
        .account("a", Seed::new().native_file("report", DOC))
        .account("b", Seed::new().native_file("other", DOC))
        .launch(Mode::OnDemand)
        .await;
    h.converge("a").await;
    h.converge("b").await;
    let id = h.remote_id("a", "report");
    let urls = tokio::join!(
        h.engine
            .native_reference_url(h.local("a").path("report.dsgdoc")),
        h.engine
            .native_reference_url(h.local("b").path("other.dsgdoc"))
    );
    assert_eq!(
        urls.0.unwrap(),
        format!("https://drive.google.com/open?id={id}")
    );
    assert!(urls
        .1
        .unwrap()
        .starts_with("https://drive.google.com/open?id="));
    let copied = h.local("a").read("report.dsgdoc");
    h.local("b").write("copy.dsgdoc", &copied);
    h.refresh("b").await;
    assert!(h
        .engine
        .native_reference_url(h.local("b").path("copy.dsgdoc"))
        .await
        .is_err());
    h.set_unavailable("a", true);
    assert_eq!(
        h.engine
            .native_reference_url(h.local("a").path("report.dsgdoc"))
            .await
            .unwrap(),
        format!("https://drive.google.com/open?id={id}")
    );
    h.set_unavailable("a", false);
    h.restart_engine().await;
    h.converge("a").await;
    assert_eq!(
        h.engine
            .native_reference_url(h.local("a").path("report.dsgdoc"))
            .await
            .unwrap(),
        format!("https://drive.google.com/open?id={id}")
    );
    assert!(h.sim.log().iter().all(|entry| !matches!(
        entry.endpoint,
        Endpoint::Download | Endpoint::UploadStart | Endpoint::UploadChunk
    )));
    h.finish().await;
}

#[tokio::test]
async fn nat03_native_local_and_remote_location_changes_keep_identity_suite_regular() {
    for mode in [Mode::Plain, Mode::OnDemand] {
        let h = Scenario::new("nat03-location")
            .with_timeout(std::time::Duration::from_secs(30))
            .account(
                "a",
                Seed::new()
                    .native_file("report.txt", DOC)
                    .remote_dir("folder"),
            )
            .launch(mode)
            .await;
        h.converge("a").await;
        let id = h.remote_id("a", "report.txt");
        h.local("a").rename("report.txt.dsgdoc", "report.dsgdoc");
        h.converge("a").await;
        assert_eq!(h.remote_id("a", "report"), id);
        h.local("a").rename("report.dsgdoc", "folder/report.dsgdoc");
        h.converge("a").await;
        assert_eq!(h.remote_id("a", "folder/report"), id);
        h.remote("a").rename(&id, "remote.txt");
        h.remote("a").move_to(&id, &h.remote_root("a"));
        h.converge("a").await;
        assert_eq!(h.remote_id("a", "remote.txt"), id);
        assert!(h.local("a").exists("remote.txt.dsgdoc"));
        assert!(h.sim.log().iter().all(|entry| !matches!(
            entry.endpoint,
            Endpoint::Download | Endpoint::UploadStart | Endpoint::UploadChunk
        )));
        h.finish().await;
    }
}

#[tokio::test]
async fn nat05_native_copies_tampering_and_removed_suffix_never_upload_suite_regular() {
    let h = Scenario::new("nat05-tamper")
        .with_timeout(std::time::Duration::from_secs(30))
        .account("a", Seed::new().native_file("report", DOC))
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    let original = h.local("a").read("report.dsgdoc");
    h.local("a").write("copy.dsgdoc", &original);
    h.local("a").write(
        "invalid.dsgdoc",
        b"DriveSync placeholder\n{\"version\":999}",
    );
    h.local("a").rename("report.dsgdoc", "report");
    h.refresh("a").await;
    h.wait_until("native edits classified conservatively", |h| {
        h.blocker("a").is_some()
    })
    .await;
    assert!(h
        .engine
        .native_reference_url(h.local("a").path("report"))
        .await
        .is_err());
    assert!(h
        .engine
        .native_reference_url(h.local("a").path("copy.dsgdoc"))
        .await
        .is_err());
    assert_eq!(
        h.remote_id("a", "report"),
        Placeholder::decode(&original)
            .unwrap()
            .identity()
            .remote_id
            .0
    );
    assert!(h.sim.log().iter().all(|entry| !matches!(
        entry.endpoint,
        Endpoint::UploadStart | Endpoint::UploadChunk
    )));
    assert_eq!(h.local("a").read("report"), original);
    h.finish().await;
}

/// Bootstraps the exact previous-release artifact and confirmed Inventory fact, after all workers stop.
/// This is test fixture construction, never a production migration bypass.
async fn legacy_fixture(h: &Harness) {
    use crate::inventory::{models::*, Inventory, InventoryConfig};
    use crate::models::{Checksum, DateTime, Evidence};
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    h.stop("a").await;
    let row = h
        .inventory("a")
        .into_iter()
        .find(|s| {
            s.identity
                .remote_id
                .as_ref()
                .is_some_and(|id| id.0 == h.remote_id("a", "report"))
        })
        .unwrap();
    h.local("a").rename("report.dsgdoc", "report.html");
    let path = h.local("a").path("report.html");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    let bytes =
        crate::providers::google::workspace::link_bytes(row.identity.remote_id.as_ref().unwrap());
    std::fs::write(&path, &bytes).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o444)).unwrap();
    let meta = std::fs::metadata(path).unwrap();
    let mut local = row.baseline.local.clone().unwrap();
    local.path = Some("report.html".into());
    local.name = Evidence::Known("report.html".into());
    local.identity = Evidence::Known(h.local("a").identity("report.html"));
    local.representation = Evidence::Known(crate::placeholder::LocalRepresentation::Content);
    local.size = Evidence::Known(bytes.len() as u64);
    local.checksum = Evidence::Known(Checksum {
        algorithm: "sha256".into(),
        value: drive::sha256_hex(&bytes),
    });
    local.modified_at = Evidence::Known(DateTime {
        unix_millis: meta.mtime() * 1000 + meta.mtime_nsec() / 1_000_000,
    });
    local.changed_at = Evidence::Known(DateTime {
        unix_millis: meta.ctime() * 1000 + meta.ctime_nsec() / 1_000_000,
    });
    let mut baseline = row.baseline.clone();
    baseline.local = Some(local.clone());
    let mut identity = row.identity.clone();
    identity.local_identity = local.identity.clone();
    let inventory = Inventory::open(InventoryConfig {
        directory: h.engine.inner.synchronization_directory.clone(),
        account_id: identity.account_id.clone(),
    })
    .unwrap();
    let result = inventory.write(InventoryWrite {
        operation_id: crate::models::Id("previous-release-fixture".into()),
        item_id: identity.item_id.clone().unwrap(),
        identity,
        expected_revision: Some(row.revision),
        effect: PersistedEffect::ConvergenceConfirmed {
            baseline,
            effect: Box::new(AppliedEffect {
                local: Some(local),
                remote: row.baseline.remote.clone(),
                remote_id: row.identity.remote_id.clone(),
                verified: true,
            }),
            parent: None,
        },
        recorded_at: crate::orchestrator::timestamp(),
    });
    assert_eq!(result.status, WriteStatus::Written);
}

#[tokio::test]
async fn nat06_managed_html_migrates_idempotently_and_real_html_survives_suite_regular() {
    super::super::run_isolated_trash_test(
        concat!(
            module_path!(),
            "::nat06_managed_html_migrates_idempotently_and_real_html_survives_suite_regular"
        ),
        async {
            for mode in [Mode::Plain, Mode::OnDemand] {
                let mut h = Scenario::new("nat06-migrate")
                    .with_timeout(std::time::Duration::from_secs(20))
                    .account(
                        "a",
                        Seed::new()
                            .native_file("report", DOC)
                            .local_file("genuine.html", b"<html>user file</html>"),
                    )
                    .launch(mode)
                    .await;
                h.converge("a").await;
                let id = h.remote_id("a", "report");
                legacy_fixture(&h).await;
                let writes = h.api_mutations("a").len();
                h.start("a", mode).await;
                h.converge("a").await;
                assert!(!h.local("a").exists("report.html"));
                assert!(h.local("a").exists("report.dsgdoc"));
                assert_eq!(h.local("a").read("genuine.html"), b"<html>user file</html>");
                assert_eq!(h.remote_id("a", "report"), id);
                assert_eq!(h.api_mutations("a").len(), writes);
                h.restart_engine().await;
                h.converge("a").await;
                assert_eq!(h.api_mutations("a").len(), writes);
                h.finish().await;
            }
        },
    )
    .await;
}

#[tokio::test]
async fn nat04_native_conflicts_use_existing_revision_bound_choices_suite_regular() {
    use crate::conflicts::{ConflictChoice, ResolveConflictRequest};
    for choice in [ConflictChoice::KeepLocal, ConflictChoice::KeepRemote] {
        let mut h = Scenario::new("nat04-conflict")
            .with_timeout(std::time::Duration::from_secs(30))
            .account("a", Seed::new().native_file("source.txt", DOC))
            .launch(Mode::OnDemand)
            .await;
        h.converge("a").await;
        let id = h.remote_id("a", "source.txt");
        h.stop("a").await;
        h.local("a").rename("source.txt.dsgdoc", "local.dsgdoc");
        h.remote("a").rename(&id, "remote");
        h.start("a", Mode::OnDemand).await;
        h.settle("a").await;
        let account = h.acct("a").account.id.clone();
        let conflicts = h.engine.list_conflicts(account.clone()).await.unwrap();
        assert_eq!(conflicts.len(), 1);
        assert!(conflicts[0].can_resolve);
        h.engine
            .resolve_conflict(ResolveConflictRequest {
                account_id: account,
                conflict_id: conflicts[0].id.clone(),
                expected_revision: conflicts[0].revision,
                choice,
            })
            .await
            .unwrap();
        h.converge("a").await;
        let name = if choice == ConflictChoice::KeepLocal {
            "local"
        } else {
            "remote"
        };
        assert_eq!(h.remote_id("a", name), id);
        assert!(h.local("a").exists(&format!("{name}.dsgdoc")));
        assert_eq!(h.requests("a", Endpoint::Download), 0);
        h.finish().await;
    }
}

#[tokio::test]
async fn nat04_native_deletions_reuse_recoverable_trash_policy_suite_regular() {
    super::super::run_isolated_trash_test(
        concat!(
            module_path!(),
            "::nat04_native_deletions_reuse_recoverable_trash_policy_suite_regular"
        ),
        async {
            for mode in [Mode::TrashPropagation, Mode::OnDemandTrash] {
                let h = Scenario::new("nat04-trash")
                    .with_timeout(std::time::Duration::from_secs(20))
                    .account(
                        "a",
                        Seed::new()
                            .native_file("local", DOC)
                            .native_file("remote", DOC),
                    )
                    .launch(mode)
                    .await;
                h.converge("a").await;
                let local = h.remote_id("a", "local");
                let remote = h.remote_id("a", "remote");
                h.local("a").trash("local.dsgdoc");
                h.remote("a").trash(&remote);
                h.converge("a").await;
                assert!(h.remote("a").is_trashed(&local));
                assert!(h.remote("a").is_trashed(&remote));
                assert!(!h.local("a").exists("remote.dsgdoc"));
                h.finish().await;
            }
        },
    )
    .await;
}

#[tokio::test]
async fn nat08_native_metadata_and_materializations_share_existing_limit_suite_extended() {
    for n in [1, 2, 4] {
        let mut seed = Seed::new();
        for i in 0..=n {
            seed = if i % 2 == 0 {
                seed.native_file(&format!("doc{i}"), DOC)
            } else {
                seed.remote_file(&format!("file{i}"), b"bytes")
            };
        }
        let h = Scenario::new("nat08-concurrency")
            .with_timeout(std::time::Duration::from_secs(30))
            .concurrency(n)
            .account("a", seed)
            .launch(Mode::OnDemand)
            .await;
        h.converge("a").await;
        let gate = Gate::new();
        h.inject("a", Endpoint::Update, Fault::Hold(gate.clone()), None);
        h.inject("a", Endpoint::Download, Fault::Hold(gate.clone()), None);
        let mut tasks = tokio::task::JoinSet::new();
        for i in 0..=n {
            if i % 2 == 0 {
                h.local("a")
                    .rename(&format!("doc{i}.dsgdoc"), &format!("renamed{i}.dsgdoc"));
            } else {
                let engine = h.engine.clone();
                let path = h.local("a").path(&format!("file{i}.dsync"));
                tasks.spawn(async move { engine.materialize_path(path).await });
            }
        }
        let handle = {
            let sessions = h.engine.inner.synchronizations.lock().await;
            sessions
                .get(&h.acct("a").account.id)
                .unwrap()
                .orchestrator
                .clone()
        };
        handle.request_refresh();
        h.wait_until("N independent native and binary effects held", |_| {
            gate.arrivals() == n && handle.snapshot().work.active_plans == n
        })
        .await;
        assert_eq!(gate.arrivals(), n);
        gate.release();
        while let Some(result) = tasks.join_next().await {
            result.unwrap().unwrap();
        }
        h.converge("a").await;
        assert_eq!(gate.arrivals(), n + 1);
        h.finish().await;
    }
}

#[tokio::test]
async fn nat06_migration_collision_preserves_both_files_and_remote_identity_suite_regular() {
    let mut h = Scenario::new("nat06-collision")
        .with_timeout(std::time::Duration::from_secs(30))
        .account("a", Seed::new().native_file("report", DOC))
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    let id = h.remote_id("a", "report");
    legacy_fixture(&h).await;
    let old = h.local("a").read("report.html");
    h.local("a")
        .write("report.dsgdoc", b"genuine unrelated binary");
    let mutations = h.api_mutations("a").len();
    h.start("a", Mode::Plain).await;
    h.settle("a").await;
    assert_eq!(h.local("a").read("report.html"), old);
    assert_eq!(
        h.local("a").read("report.dsgdoc"),
        b"genuine unrelated binary"
    );
    assert_eq!(h.remote_id("a", "report"), id);
    assert_eq!(h.api_mutations("a").len(), mutations);
    assert!(h.blocker("a").is_some());
    h.finish().await;
}

#[tokio::test]
async fn nat09_native_metadata_denial_and_remote_outage_recover_without_transfer_suite_regular() {
    let mut h = Scenario::new("nat09-recovery")
        .with_timeout(std::time::Duration::from_secs(30))
        .account("a", Seed::new().native_file("report", DOC))
        .launch(Mode::OnDemand)
        .await;
    h.converge("a").await;
    let id = h.remote_id("a", "report");
    h.inject("a", Endpoint::Update, Fault::Status(403), None);
    h.local("a").rename("report.dsgdoc", "renamed.dsgdoc");
    h.refresh("a").await;
    h.wait_until("native metadata authorization refusal observed", |h| {
        h.sim
            .log()
            .iter()
            .any(|entry| entry.endpoint == Endpoint::Update && entry.status == 403)
    })
    .await;
    assert!(h.local("a").exists("renamed.dsgdoc"));
    assert_eq!(h.remote_id("a", "report"), id);
    h.sim.clear_faults();
    // Reconnection starts a fresh session; a denied write is not blindly retried on identical evidence.
    h.restart_engine().await;
    h.converge("a").await;
    assert_eq!(h.remote_id("a", "renamed"), id);
    h.set_unavailable("a", true);
    h.remote("a").rename(&id, "after-outage");
    h.refresh("a").await;
    h.wait_until("outage observed", |h| {
        h.sim.log().iter().any(|entry| entry.status == 503)
    })
    .await;
    assert!(h.local("a").exists("renamed.dsgdoc"));
    h.set_unavailable("a", false);
    h.converge("a").await;
    assert_eq!(h.remote_id("a", "after-outage"), id);
    assert!(h.local("a").exists("after-outage.dsgdoc"));
    assert!(h.sim.log().iter().all(|entry| !matches!(
        entry.endpoint,
        Endpoint::Download | Endpoint::UploadStart | Endpoint::UploadChunk
    )));
    h.engine
        .disconnect_account(crate::accounts::RemoveAccountRequest {
            account_id: h.acct("a").account.id.clone(),
        })
        .await
        .unwrap();
    assert!(h
        .engine
        .native_reference_url(h.local("a").path("after-outage.dsgdoc"))
        .await
        .is_err());
    assert!(h.local("a").exists("after-outage.dsgdoc"));
    h.finish().await;
}
