//! Failures, interruptions and recovery.
//!
//! Retries follow the Engine's own schedule (first retry after seconds), so these scenarios are
//! the slowest of the suite. Waits end on provider-visible events, never on elapsed time.
use super::{super::*, bytes};
use drive::Mutation;

fn creates(h: &Harness, label: &str) -> usize {
    h.api_mutations(label)
        .iter()
        .filter(|m| matches!(m, Mutation::Create { .. }))
        .count()
}
fn named(h: &Harness, label: &str, name: &str) -> usize {
    h.remote(label)
        .children(&h.remote_root(label))
        .iter()
        .filter(|(n, _)| n == name)
        .count()
}

#[tokio::test]
async fn a_failed_download_leaves_no_partial_file_and_is_retried_suite_regular() {
    let content = bytes(1, 90_000);
    let h = Scenario::new("download-fails")
        .account("a", Seed::new().remote_file("big.bin", &content))
        .prepare()
        .await;
    h.inject("a", Endpoint::Download, Fault::Status(500), Some(1));
    let mut h = h;
    h.start("a", Mode::Plain).await;
    h.wait_until("the injected download failure", |h| h.faults_hit("a") == 1)
        .await;
    assert!(
        !h.local("a").exists("big.bin"),
        "a failed transfer must not publish the file"
    );
    h.converge("a").await;
    assert_eq!(h.local("a").read("big.bin"), content);
    assert_eq!(
        h.requests("a", Endpoint::Download),
        2,
        "one failed attempt and exactly one retry"
    );
    h.finish().await;
}

#[tokio::test]
async fn a_truncated_download_is_never_published_suite_regular() {
    let content = bytes(2, 90_000);
    let mut h = Scenario::new("download-truncated")
        .account("a", Seed::new().remote_file("big.bin", &content))
        .prepare()
        .await;
    h.inject("a", Endpoint::Download, Fault::Truncate(30_000), Some(1));
    h.start("a", Mode::Plain).await;
    h.wait_until("the truncated response", |h| h.faults_hit("a") == 1)
        .await;
    assert!(
        !h.local("a").exists("big.bin"),
        "partial content must not appear under the final name"
    );
    h.converge("a").await;
    assert_eq!(h.local("a").read("big.bin"), content);
    h.finish().await;
}

#[tokio::test]
async fn a_failed_upload_is_retried_without_duplicating_the_remote_item_suite_regular() {
    let content = bytes(3, 90_000);
    let mut h = Scenario::new("upload-fails")
        .account("a", Seed::new().local_file("up.bin", &content))
        .prepare()
        .await;
    h.inject("a", Endpoint::UploadChunk, Fault::Status(500), Some(1));
    h.start("a", Mode::Plain).await;
    h.wait_until("the injected upload failure", |h| h.faults_hit("a") == 1)
        .await;
    assert_eq!(
        named(&h, "a", "up.bin"),
        0,
        "nothing may be visible before the upload completes"
    );
    h.converge("a").await;
    assert_eq!(named(&h, "a", "up.bin"), 1);
    assert_eq!(h.remote("a").read(&h.remote_id("a", "up.bin")), content);
    assert_eq!(
        creates(&h, "a"),
        1,
        "the retry reuses the reserved identity"
    );
    h.finish().await;
}

#[tokio::test]
async fn a_provider_outage_defers_work_and_resumes_after_recovery_suite_extended() {
    let mut h = Scenario::new("outage")
        .account("a", Seed::new().remote_file("base.txt", b"base"))
        .prepare()
        .await;
    h.start("a", Mode::Plain).await;
    h.converge("a").await;
    h.set_unavailable("a", true);
    h.note("local: create during the outage; remote: modify during the outage");
    h.local("a").write("during.txt", b"written while offline");
    h.remote("a")
        .modify(&h.remote_id("a", "base.txt"), b"base changed");
    let served = h.requests("a", Endpoint::Other)
        + h.requests("a", Endpoint::Metadata)
        + h.requests("a", Endpoint::Changes);
    h.refresh("a").await;
    h.wait_until("requests refused during the outage", |h| {
        h.sim.log().iter().filter(|l| l.status == 503).count() >= 2 && served < usize::MAX
    })
    .await;
    assert!(
        !h.converged("a"),
        "an outage must not be reported as convergence"
    );
    assert!(!h.remote_has("a", "during.txt"));
    h.set_unavailable("a", false);
    h.converge("a").await;
    assert_eq!(
        h.remote("a").read(&h.remote_id("a", "during.txt")),
        b"written while offline"
    );
    assert_eq!(h.local("a").read("base.txt"), b"base changed");
    let expected_violations = super::super::invariants::check_expected_files(
        &h,
        "a",
        &[
            ("base.txt".into(), b"base changed".to_vec()),
            ("during.txt".into(), b"written while offline".to_vec()),
        ],
    );
    assert!(expected_violations.is_empty(), "{expected_violations:#?}");
    h.finish().await;
}

#[tokio::test]
async fn a_lost_upload_response_is_reconciled_without_duplicates_suite_extended() {
    let content = bytes(4, 90_000);
    let mut h = Scenario::new("lost-response")
        .account("a", Seed::new().local_file("lost.bin", &content))
        .prepare()
        .await;
    h.inject("a", Endpoint::UploadChunk, Fault::DropAfterApply, Some(1));
    h.start("a", Mode::Plain).await;
    h.wait_until("the lost response", |h| h.faults_hit("a") == 1)
        .await;
    h.converge("a").await;
    assert_eq!(
        named(&h, "a", "lost.bin"),
        1,
        "the applied effect must be recognized, not repeated"
    );
    assert_eq!(h.remote("a").read(&h.remote_id("a", "lost.bin")), content);
    assert_eq!(creates(&h, "a"), 1);
    h.finish().await;
}

#[tokio::test]
async fn restart_after_an_unconfirmed_effect_recovers_without_replay_suite_extended() {
    let content = bytes(5, 90_000);
    let mut h = Scenario::new("restart-unconfirmed")
        .account("a", Seed::new().local_file("r.bin", &content))
        .prepare()
        .await;
    h.inject("a", Endpoint::UploadChunk, Fault::DropAfterApply, Some(1));
    h.start("a", Mode::Plain).await;
    h.wait_until("the lost response", |h| h.faults_hit("a") == 1)
        .await;
    h.restart_engine().await;
    h.converge("a").await;
    assert_eq!(named(&h, "a", "r.bin"), 1);
    assert_eq!(h.remote("a").read(&h.remote_id("a", "r.bin")), content);
    assert_eq!(creates(&h, "a"), 1, "recovery must not replay the upload");
    h.finish().await;
}

#[tokio::test]
async fn a_crash_during_an_upload_resumes_without_duplicates_suite_extended() {
    let content = bytes(6, 600_000);
    let mut h = Scenario::new("crash-upload")
        .account("a", Seed::new().local_file("c.bin", &content))
        .prepare()
        .await;
    let gate = Gate::new();
    h.inject(
        "a",
        Endpoint::UploadChunk,
        Fault::Hold(gate.clone()),
        Some(1),
    );
    h.start("a", Mode::Plain).await;
    h.wait_gate(&gate).await;
    h.note("crash while the first chunk is held by the provider");
    h.crash_engine().await;
    gate.release();
    h.converge("a").await;
    assert_eq!(named(&h, "a", "c.bin"), 1);
    assert_eq!(h.remote("a").read(&h.remote_id("a", "c.bin")), content);
    assert_eq!(creates(&h, "a"), 1);
    h.finish().await;
}

#[tokio::test]
async fn a_crash_during_a_download_never_leaves_a_corrupt_file_suite_extended() {
    let content = bytes(7, 600_000);
    let mut h = Scenario::new("crash-download")
        .account("a", Seed::new().remote_file("d.bin", &content))
        .prepare()
        .await;
    let gate = Gate::new();
    h.inject("a", Endpoint::Download, Fault::Hold(gate.clone()), Some(1));
    h.start("a", Mode::Plain).await;
    h.wait_gate(&gate).await;
    assert!(!h.local("a").exists("d.bin"));
    h.crash_engine().await;
    gate.release();
    h.converge("a").await;
    assert_eq!(h.local("a").read("d.bin"), content);
    assert!(h.api_mutations("a").is_empty());
    h.finish().await;
}

#[tokio::test]
async fn a_failing_item_does_not_block_independent_items_and_recovers_when_the_fault_clears_suite_extended(
) {
    let (good, bad) = (bytes(8, 5_000), bytes(9, 90_000));
    let mut h = Scenario::new("one-bad-item")
        .account(
            "a",
            Seed::new()
                .remote_file("good.bin", &good)
                .remote_file("bad.bin", &bad),
        )
        .prepare()
        .await;
    let bad_id = h.remote_id("a", "bad.bin");
    h.inject_for("a", Endpoint::Download, &bad_id, Fault::Status(500), None);
    h.start("a", Mode::Plain).await;
    h.wait_until("the independent item to synchronize", |h| {
        h.local("a").exists("good.bin")
    })
    .await;
    h.wait_until("the failing item to be attempted", |h| {
        h.faults_hit("a") >= 1
    })
    .await;
    assert_eq!(h.local("a").read("good.bin"), good);
    assert!(
        !h.local("a").exists("bad.bin"),
        "a failing item must not leave a partial file"
    );
    assert!(!h.converged("a"));
    h.clear_faults();
    h.converge("a").await;
    assert_eq!(h.local("a").read("bad.bin"), bad);
    h.finish().await;
}

#[tokio::test]
async fn a_slow_provider_delays_but_never_corrupts_suite_regular() {
    let (down, up) = (bytes(10, 90_000), bytes(11, 90_000));
    let mut h = Scenario::new("slow")
        .account(
            "a",
            Seed::new()
                .remote_file("down.bin", &down)
                .local_file("up.bin", &up),
        )
        .prepare()
        .await;
    let delay = Fault::Delay(std::time::Duration::from_millis(250));
    h.inject("a", Endpoint::Download, delay.clone(), Some(2));
    h.inject("a", Endpoint::UploadChunk, delay.clone(), Some(2));
    h.inject("a", Endpoint::Changes, delay, Some(2));
    h.start("a", Mode::Plain).await;
    h.converge("a").await;
    assert_eq!(h.local("a").read("down.bin"), down);
    assert_eq!(h.remote("a").read(&h.remote_id("a", "up.bin")), up);
    assert_eq!(creates(&h, "a"), 1);
    h.finish().await;
}

/// A changed source invalidates an uncertain initial upload; retain both the intent and new bytes.
#[tokio::test]
async fn a_changed_source_after_a_lost_upload_start_remains_protected_suite_extended() {
    let content = bytes(12, 90_000);
    let mut h = Scenario::new("lost-request")
        .account("a", Seed::new().local_file("lost.bin", &content))
        .prepare()
        .await;
    h.inject("a", Endpoint::UploadStart, Fault::Drop, Some(1));
    h.start("a", Mode::Plain).await;
    h.wait_until("the dropped request", |h| h.faults_hit("a") == 1)
        .await;
    h.wait_until("the recovery blocker", |h| {
        h.blocker("a") == Some(crate::SynchronizationIssueKind::RecoveryRequired)
    })
    .await;
    h.stop_sources("a").await;
    let changed = bytes(13, 90_000);
    h.local("a").write("lost.bin", &changed);
    h.restart_engine().await;
    h.observe_cycles("a", 2).await;
    assert_eq!(h.local("a").read("lost.bin"), changed);
    assert_eq!(named(&h, "a", "lost.bin"), 0);
    assert_eq!(
        h.requests("a", Endpoint::UploadStart),
        1,
        "an uncertain effect must not be replayed"
    );
    h.wait_until("the unconfirmed effect to be published", |h| {
        h.view("a")
            .is_some_and(|v| v.state.attention.unconfirmed_effects)
    })
    .await;
    assert!(!h.converged("a"));
    h.finish().await;
}

#[tokio::test]
async fn unrecorded_upload_sessions_recover_with_the_reserved_identity_suite_extended() {
    for (fault, restart, size, expired_replacement) in [
        (Fault::Drop, false, 0, false),
        (Fault::Drop, true, 600_000, false),
        (Fault::DropAfterApply, false, 90_000, false),
        (Fault::DropAfterApply, true, 600_000, false),
        (Fault::Drop, false, 90_000, true),
    ] {
        let content = bytes(14, size);
        let mut h = Scenario::new("f5-unrecorded-session")
            .account("a", Seed::new().local_file("f.bin", &content))
            .prepare()
            .await;
        h.inject("a", Endpoint::UploadStart, fault, Some(1));
        if expired_replacement {
            h.inject("a", Endpoint::UploadChunk, Fault::Status(404), Some(1));
        }
        h.start("a", Mode::Plain).await;
        h.wait_until("lost initial-session response", |h| h.faults_hit("a") == 1)
            .await;
        let inventory = h.inventory("a");
        let row = inventory
            .iter()
            .find(|s| s.local_path.as_ref().is_some_and(|p| p.ends_with("f.bin")))
            .unwrap();
        let record = row
            .pending_operations
            .iter()
            .find_map(|p| p.recovery.as_ref())
            .unwrap();
        let reserved = record.reserved_remote_id.clone().unwrap();
        let item = row.identity.item_id.clone();
        if restart {
            h.restart_engine().await;
        }
        h.converge("a").await;
        assert_eq!(h.remote_id("a", "f.bin"), reserved.0);
        assert_eq!(h.inventory("a")[0].identity.item_id, item);
        assert_eq!(h.local("a").read("f.bin"), content);
        assert_eq!(h.remote("a").read(&reserved.0), content);
        assert_eq!(creates(&h, "a"), 1);
        assert_eq!(
            h.requests("a", Endpoint::UploadStart),
            if expired_replacement { 3 } else { 2 }
        );
        h.finish().await;
    }
}

#[tokio::test]
async fn lost_metadata_and_trash_responses_recover_without_replaying_effects_suite_extended() {
    super::super::run_isolated_trash_test(
        concat!(
            module_path!(),
            "::lost_metadata_and_trash_responses_recover_without_replaying_effects_suite_extended"
        ),
        async {
            for case in ["rename", "move", "trash"] {
                let mut h = Scenario::new("f5-metadata-recovery")
                    .account(
                        "a",
                        Seed::new().local_file("f.txt", b"preserved").local_dir("T"),
                    )
                    .launch(Mode::TrashPropagation)
                    .await;
                h.converge("a").await;
                let id = h.remote_id("a", "f.txt");
                let gate = Gate::new();
                h.inject_for(
                    "a",
                    Endpoint::Update,
                    &id,
                    Fault::HoldAfterApply(gate.clone()),
                    Some(1),
                );
                match case {
                    "rename" => h.local("a").rename("f.txt", "renamed.txt"),
                    "move" => h.local("a").rename("f.txt", "T/f.txt"),
                    "trash" => h.local("a").trash("f.txt"),
                    _ => unreachable!(),
                }
                h.wait_gate(&gate).await;
                h.crash_engine().await;
                gate.release();
                h.converge("a").await;
                match case {
                    "rename" => assert_eq!(h.remote_id("a", "renamed.txt"), id),
                    "move" => assert_eq!(h.remote_id("a", "T/f.txt"), id),
                    "trash" => {
                        assert!(h.remote("a").is_trashed(&id));
                        assert!(h.in_local_trash("a", "f.txt", b"preserved"));
                    }
                    _ => unreachable!(),
                }
                assert_eq!(h.requests("a", Endpoint::Update), 1, "{case}");
                h.finish().await;
            }
        },
    )
    .await;
}

/// Stop a partial initial sync, reorganize only the remote while stopped,
/// then reopen. Material equality must not leave waits owned by the old wrapper path.
#[tokio::test]
async fn remote_reparenting_after_partial_initial_download_retires_old_paths_suite_extended() {
    super::super::run_isolated_trash_test(
        concat!(
            module_path!(),
            "::remote_reparenting_after_partial_initial_download_retires_old_paths_suite_extended"
        ),
        async {
            for shutdown in ["graceful", "after-failures", "first-download"] {
                let mut h = Scenario::new("f4-stopped-remote-reparent")
                    .account(
                        "a",
                        Seed::new()
                            .remote_file("Backups/Documents/doc.bin", b"document")
                            .remote_file("Backups/Images/image.bin", b"image")
                            .remote_file("Backups/Videos/video.bin", b"video"),
                    )
                    .prepare()
                    .await;
                let wrapper = h.remote_id("a", "Backups");
                let directories = ["Documents", "Images", "Videos"]
                    .map(|name| (name, h.remote_id("a", &format!("Backups/{name}"))));
                let files = [
                    ("Documents/doc.bin", b"document".as_slice()),
                    ("Images/image.bin", b"image".as_slice()),
                    ("Videos/video.bin", b"video".as_slice()),
                ]
                .map(|(path, content)| {
                    (path, content, h.remote_id("a", &format!("Backups/{path}")))
                });
                h.note(format!("shutdown variant: {shutdown}"));
                let gate = Gate::new();
                if shutdown == "first-download" {
                    h.inject("a", Endpoint::Download, Fault::Hold(gate.clone()), Some(1));
                } else {
                    h.inject("a", Endpoint::Download, Fault::Status(503), None);
                }
                h.start("a", Mode::TrashPropagation).await;
                if shutdown == "first-download" {
                    h.wait_gate(&gate).await;
                    assert!(h.local("a").tree().iter().all(|e| e.directory));
                } else {
                    h.wait_until(
                        "initial directories exist without their file contents",
                        |h| {
                            directories
                                .iter()
                                .all(|(name, _)| h.local("a").exists(&format!("Backups/{name}")))
                                && h.faults_hit("a") > 0
                        },
                    )
                    .await;
                }
                assert!(files
                    .iter()
                    .all(|(path, _, _)| !h.local("a").exists(&format!("Backups/{path}"))));
                h.note("close after directory creation, before initial downloads complete");
                if shutdown != "graceful" {
                    if shutdown == "after-failures" {
                        h.clear_faults();
                        h.inject("a", Endpoint::Download, Fault::Hold(gate.clone()), Some(1));
                        h.refresh("a").await;
                        h.wait_gate(&gate).await;
                    }
                    // Leave a real interrupted download intent, then reopen without workers.
                    h.started.clear();
                    h.crash_engine().await;
                    gate.release();
                } else {
                    h.stop("a").await;
                    // Reuse the reopen seam without auto-start: edits occur with no observers.
                    h.started.clear();
                    h.crash_engine().await;
                }
                h.clear_faults();
                let root = h.remote_root("a");
                for (_, id) in &directories {
                    h.remote("a").move_to(id, &root);
                }
                h.remote("a").trash(&wrapper);
                h.note("reopen after remote reparenting and wrapper trash");
                h.start("a", Mode::TrashPropagation).await;
                h.converge("a").await;
                assert!(h.remote("a").is_trashed(&wrapper));
                assert!(!h.local("a").exists("Backups"));
                for (name, id) in directories {
                    assert_eq!(h.remote_id("a", name), id);
                }
                for (path, content, id) in files {
                    assert_eq!(h.local("a").read(path), content);
                    assert_eq!(h.remote_id("a", path), id);
                }
                assert!(h.stale_pending("a").is_none());
                assert_eq!(h.view_pending("a"), 0);
                h.finish().await;
            }
        },
    )
    .await;
}

#[tokio::test]
async fn a_metadata_request_held_before_apply_is_not_proven_absent_after_crash_suite_extended() {
    super::super::run_isolated_trash_test(concat!(module_path!(), "::a_metadata_request_held_before_apply_is_not_proven_absent_after_crash_suite_extended"), metadata_requests_in_flight()).await;
}
async fn metadata_requests_in_flight() {
    for workers in [1, 2, 4] {
        for action in ["rename", "move", "trash"] {
            let mut h = Scenario::new("metadata-request-in-flight")
                .concurrency(workers)
                .account(
                    "a",
                    Seed::new().local_file("f.txt", b"content").local_dir("dst"),
                )
                .launch(Mode::TrashPropagation)
                .await;
            h.converge("a").await;
            let identity = h.remote_id("a", "f.txt");
            let before = h.remote("a").revision();
            let writes_before = h.api_mutations("a").len();
            let old_request = Gate::new();
            h.inject(
                "a",
                Endpoint::Update,
                Fault::Hold(old_request.clone()),
                Some(1),
            );
            let destination = if action == "move" {
                "dst/f.txt"
            } else {
                "renamed.txt"
            };
            if action == "trash" {
                h.local("a").trash("f.txt");
            } else {
                h.local("a").rename("f.txt", destination);
            }
            h.refresh("a").await;
            h.wait_gate(&old_request).await;
            h.stop_sources("a").await;
            let capture = Gate::new();
            let retry = Gate::new();
            h.inject("a", Endpoint::List, Fault::Hold(capture.clone()), Some(1));
            h.inject("a", Endpoint::Update, Fault::Hold(retry.clone()), None);
            h.crash_engine().await;
            h.wait_until(
                "the recovery probe completed or conditionally resumed the intent",
                |h| {
                    retry.arrivals() > 0
                        || h.inventory("a")
                            .iter()
                            .flat_map(|s| &s.pending_operations)
                            .any(|op| op.recovery_diagnostic.is_some())
                },
            )
            .await;
            assert!(
                retry.arrivals() > 0,
                "unchanged metadata must resume the same conditional intent"
            );
            let retained = h
                .inventory("a")
                .iter()
                .flat_map(|s| &s.pending_operations)
                .any(|op| {
                    matches!(
                        op.action,
                        crate::models::OperationAction::RenameRemote
                            | crate::models::OperationAction::MoveRemote
                            | crate::models::OperationAction::TrashRemote
                    ) && matches!(
                        op.state,
                        crate::inventory::models::OperationState::Pending
                            | crate::inventory::models::OperationState::Running
                            | crate::inventory::models::OperationState::AppliedUnconfirmed
                    )
                });
            assert!(retained || h.remote("a").revision() > before,
                "an unchanged remote observation cannot retire an intent while its original request can still apply");
            assert_ne!(
                h.view("a").unwrap().state.convergence,
                Convergence::Confirmed
            );
            old_request.release();
            retry.release();
            capture.release();
            h.converge("a").await;
            assert_eq!(
                h.api_mutations("a").len(),
                writes_before + 1,
                "at most one conditional mutation succeeds"
            );
            if action == "trash" {
                assert!(h.remote("a").is_trashed(&identity));
                assert_eq!(h.remote("a").read(&identity), b"content");
            } else {
                assert_eq!(h.remote_id("a", destination), identity);
                assert_eq!(h.local("a").read(destination), b"content");
            }
            h.finish().await;
        }
    }
}

/// A failed transport does not authorize a new execution identity for a conditional write.
#[tokio::test]
async fn dropped_metadata_requests_resume_the_original_intent_suite_extended() {
    super::super::run_isolated_trash_test(
        concat!(
            module_path!(),
            "::dropped_metadata_requests_resume_the_original_intent_suite_extended"
        ),
        dropped_metadata_requests(),
    )
    .await;
}
async fn dropped_metadata_requests() {
    for action in ["rename", "move", "trash"] {
        let mut h = Scenario::new("metadata-request-dropped")
            .concurrency(2)
            .account(
                "a",
                Seed::new().local_file("f.txt", b"content").local_dir("dst"),
            )
            .launch(Mode::TrashPropagation)
            .await;
        h.converge("a").await;
        let identity = h.remote_id("a", "f.txt");
        let writes = h.api_mutations("a").len();
        h.inject("a", Endpoint::Update, Fault::Drop, Some(1));
        let retry = Gate::new();
        h.inject("a", Endpoint::Update, Fault::Hold(retry.clone()), None);
        let destination = if action == "move" {
            "dst/f.txt"
        } else {
            "renamed.txt"
        };
        if action == "trash" {
            h.local("a").trash("f.txt");
        } else {
            h.local("a").rename("f.txt", destination);
        }
        h.refresh("a").await;
        h.wait_until("the request was dropped before its effect", |h| {
            h.faults_hit("a") >= 1
        })
        .await;
        h.crash_engine().await;
        h.wait_gate(&retry).await;
        let executions: Vec<_> = h
            .inventory("a")
            .iter()
            .flat_map(|s| &s.pending_operations)
            .filter(|op| {
                matches!(
                    op.action,
                    crate::models::OperationAction::RenameRemote
                        | crate::models::OperationAction::MoveRemote
                        | crate::models::OperationAction::TrashRemote
                )
            })
            .map(|op| op.id.clone())
            .collect();
        assert_eq!(
            executions.len(),
            1,
            "resumption must reuse the durable intent"
        );
        retry.release();
        h.converge("a").await;
        let after: Vec<_> = h
            .inventory("a")
            .iter()
            .flat_map(|s| &s.pending_operations)
            .filter(|op| {
                matches!(
                    op.action,
                    crate::models::OperationAction::RenameRemote
                        | crate::models::OperationAction::MoveRemote
                        | crate::models::OperationAction::TrashRemote
                )
            })
            .map(|op| op.id.clone())
            .collect();
        assert_eq!(after, executions);
        assert_eq!(h.api_mutations("a").len(), writes + 1);
        if action == "trash" {
            assert!(h.remote("a").is_trashed(&identity));
        } else {
            assert_eq!(h.remote_id("a", destination), identity);
        }
        h.finish().await;
    }
}

#[tokio::test]
async fn a_changed_source_during_metadata_recovery_never_advances_baseline_suite_extended() {
    let mut h = Scenario::new("metadata-recovery-source-changed")
        .account("a", Seed::new().local_file("f.txt", b"original"))
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    let old = Gate::new();
    h.inject("a", Endpoint::Update, Fault::Hold(old.clone()), Some(1));
    h.local("a").rename("f.txt", "renamed.txt");
    h.refresh("a").await;
    h.wait_gate(&old).await;
    h.stop_sources("a").await;
    let retry = Gate::new();
    h.inject("a", Endpoint::Update, Fault::Hold(retry.clone()), None);
    h.crash_engine().await;
    h.wait_until(
        "recovery reached the held retry or reported its assessment",
        |h| {
            retry.arrivals() > 0
                || h.inventory("a")
                    .iter()
                    .flat_map(|s| &s.pending_operations)
                    .any(|op| {
                        op.action == crate::models::OperationAction::RenameRemote
                            && op.recovery_diagnostic.is_some()
                    })
        },
    )
    .await;
    assert!(
        retry.arrivals() > 0,
        "conditional retry was not dispatched: {}",
        h.dump()
    );
    h.local("a")
        .write("renamed.txt", b"new source during recovery");
    old.release();
    retry.release();
    h.wait_until("the changed source remains protected by recovery", |h| {
        h.blocker("a") == Some(crate::SynchronizationIssueKind::RecoveryRequired)
    })
    .await;
    assert_ne!(
        h.view("a").unwrap().state.convergence,
        Convergence::Confirmed
    );
    assert_eq!(
        h.local("a").read("renamed.txt"),
        b"new source during recovery"
    );
    let inventory = h.inventory("a");
    let item = inventory
        .iter()
        .find(|s| s.identity.remote_id.is_some())
        .unwrap();
    assert_eq!(
        item.baseline.remote.as_ref().unwrap().name,
        crate::models::Evidence::Known("f.txt".into())
    );
    assert!(item.pending_operations.iter().any(|op| op.action
        == crate::models::OperationAction::RenameRemote
        && op.state != crate::inventory::models::OperationState::Confirmed));
    h.finish().await;
}
