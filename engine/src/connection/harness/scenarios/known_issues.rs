//! Original stability-audit reproductions and permanent regressions.
//!
//! Behavioral oracles remain in regular/extended suites. F4's acceptance is a
//! gated schedule that fails the original Engine before the held upload receipt;
//! the historical uncontrolled loop remains additional extended coverage.
use super::super::*;
use crate::sync_view::Convergence;

async fn established(seed: Seed, mode: Mode) -> Harness {
    let h = Scenario::new("known-issue")
        .account("a", seed)
        .launch(mode)
        .await;
    h.converge("a").await;
    h
}

/// Confirmed descendant tombstones remain durable history without blocking legitimate trash.
#[tokio::test]
async fn emptied_directory_trash_ignores_confirmed_child_tombstones_suite_regular() {
    super::super::run_isolated_trash_test(
        concat!(
            module_path!(),
            "::emptied_directory_trash_ignores_confirmed_child_tombstones_suite_regular"
        ),
        async {
            let h = established(
                Seed::new().local_file("d/x.txt", b"x"),
                Mode::TrashPropagation,
            )
            .await;
            h.note("local: trash d/x.txt, wait; then trash the now empty d");
            h.local("a").trash("d/x.txt");
            h.converge("a").await;
            let id = h.remote_id("a", "d");
            h.local("a").trash("d");
            h.converge("a").await;
            assert!(h.remote("a").is_trashed(&id));
            assert!(h.converged("a"));
            h.finish().await;
        },
    )
    .await;
}

/// Original desired-behavior reproduction for F2.
#[tokio::test]
async fn emptied_directory_trash_should_converge_suite_regular() {
    super::super::run_isolated_trash_test(
        concat!(
            module_path!(),
            "::emptied_directory_trash_should_converge_suite_regular"
        ),
        async {
            let h = established(
                Seed::new().local_file("d/x.txt", b"x"),
                Mode::TrashPropagation,
            )
            .await;
            let id = h.remote_id("a", "d");
            h.local("a").trash("d/x.txt");
            h.converge("a").await;
            h.local("a").trash("d");
            h.converge("a").await;
            assert!(h.remote("a").is_trashed(&id));
            h.finish().await;
        },
    )
    .await;
}

/// F1: the published view says Confirmed/Synchronized while an operation is deterministically in
/// flight (held after the provider applied it, before any response).
#[tokio::test]
async fn published_convergence_is_withdrawn_while_an_upload_is_in_flight_suite_regular() {
    let h = Scenario::new("f1")
        .account("a", Seed::new().local_file("base.txt", b"base"))
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    let gate = Gate::new();
    h.inject(
        "a",
        Endpoint::UploadChunk,
        Fault::HoldAfterApply(gate.clone()),
        Some(1),
    );
    h.local("a").write("new.txt", b"new content");
    h.wait_gate(&gate).await;
    let view = h.view("a").unwrap();
    let running = h
        .status("a")
        .is_some_and(|s| s.state == SynchronizationState::Running);
    let inventory = h.inventory("a");
    assert!(inventory
        .iter()
        .flat_map(|s| &s.pending_operations)
        .any(|p| { p.state == crate::inventory::models::OperationState::Running }));
    assert_eq!(
        h.remote("a").read(&h.remote_id("a", "new.txt")),
        b"new content"
    );
    assert_ne!(
        h.engine.synchronization_view().state.convergence,
        Convergence::Confirmed
    );
    assert!(running, "the upload must be in flight");
    assert_ne!(
        view.state.convergence,
        Convergence::Confirmed,
        "published {:?}",
        view.state
    );
    gate.release();
    h.converge("a").await;
    h.finish().await;
}

/// F3: an unresolved conflict, with different content on each side, is published as converged.
#[tokio::test]
async fn published_convergence_is_withdrawn_during_an_unresolved_conflict_suite_regular() {
    let h = Scenario::new("f3")
        .account("a", Seed::new().local_file("f.txt", b"base"))
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    h.local("a").write("f.txt", b"local edit");
    h.remote("a")
        .modify(&h.remote_id("a", "f.txt"), b"remote edit");
    h.settle("a").await;
    h.observe_cycles("a", 5).await;
    assert_eq!(h.unresolved_conflicts("a"), ["f.txt"]);
    assert_eq!(h.local("a").read("f.txt"), b"local edit");
    assert_eq!(
        h.remote("a").read(&h.remote_id("a", "f.txt")),
        b"remote edit"
    );
    assert_ne!(
        h.engine.synchronization_view().state.convergence,
        Convergence::Confirmed
    );
    let view = h.view("a").unwrap();
    assert_ne!(
        view.state.convergence,
        Convergence::Confirmed,
        "published {:?}",
        view.state
    );
    assert!(
        view.state.attention.conflicts > 0,
        "the conflict must be counted: {:?}",
        view.state.attention
    );
    h.finish().await;
}

/// F4: a local file added inside a directory that the remote renames concurrently can leave a
/// published pending item for the pre-rename path after data converges. Preserve
/// this historical uncontrolled schedule in addition to the deterministic gated oracle.
#[tokio::test]
async fn a_concurrent_rename_and_addition_leaves_no_stale_pending_item_suite_extended() {
    for round in 0..80 {
        let h = Scenario::new("f4")
            .account("a", Seed::new().local_file("A/one.txt", b"1"))
            .launch(Mode::Plain)
            .await;
        h.converge("a").await;
        h.remote("a").rename(&h.remote_id("a", "A"), "B");
        h.local("a").write("A/two.txt", b"2");
        h.converge_data("a").await;
        h.observe_cycles("a", 2).await;
        if let Some(path) = h.stale_pending("a") {
            h.fail(&format!(
                "round {round}: pending item for vanished path {path} is still published"
            ));
        }
        h.finish().await;
    }
}

/// F5: a lost upload start must recover conclusively without losing its durable item identity.
#[tokio::test]
async fn a_lost_upload_start_should_recover_and_converge_suite_regular() {
    let content = vec![7u8; 90_000];
    let mut h = Scenario::new("f5")
        .account("a", Seed::new().local_file("lost.bin", &content))
        .prepare()
        .await;
    h.inject("a", Endpoint::UploadStart, Fault::Drop, Some(1));
    h.start("a", Mode::Plain).await;
    h.converge("a").await;
    assert_eq!(h.remote("a").read(&h.remote_id("a", "lost.bin")), content);
    h.finish().await;
}

/// Material dispatch must withdraw the proof before provider effects, across action kinds.
#[tokio::test]
async fn material_dispatch_withdraws_account_and_global_proofs_suite_extended() {
    for case in ["update", "rename", "move", "download"] {
        let h = established(
            Seed::new()
                .local_file("f.txt", b"base")
                .local_file("T/keep.txt", b"keep"),
            Mode::Plain,
        )
        .await;
        let gate = Gate::new();
        let endpoint = match case {
            "update" => Endpoint::UploadChunk,
            "download" => Endpoint::Download,
            _ => Endpoint::Update,
        };
        h.inject("a", endpoint, Fault::HoldAfterApply(gate.clone()), Some(1));
        match case {
            "update" => h.local("a").write("f.txt", b"changed"),
            "rename" => h.local("a").rename("f.txt", "renamed.txt"),
            "move" => h.local("a").rename("f.txt", "T/f.txt"),
            "download" => h.remote("a").modify(&h.remote_id("a", "f.txt"), b"remote"),
            _ => unreachable!(),
        }
        h.refresh("a").await;
        h.wait_gate(&gate).await;
        assert_ne!(
            h.view("a").unwrap().state.convergence,
            Convergence::Confirmed,
            "{case}"
        );
        assert_ne!(
            h.engine.synchronization_view().state.convergence,
            Convergence::Confirmed,
            "{case}"
        );
        assert!(!h.converged("a"));
        gate.release();
        h.converge("a").await;
        h.finish().await;
    }
}

#[tokio::test]
async fn held_trash_response_cannot_confirm_convergence_suite_regular() {
    super::super::run_isolated_trash_test(
        concat!(
            module_path!(),
            "::held_trash_response_cannot_confirm_convergence_suite_regular"
        ),
        async {
            let h = established(
                Seed::new().local_file("f.txt", b"protected"),
                Mode::TrashPropagation,
            )
            .await;
            let id = h.remote_id("a", "f.txt");
            let gate = Gate::new();
            h.inject(
                "a",
                Endpoint::Update,
                Fault::HoldAfterApply(gate.clone()),
                Some(1),
            );
            h.local("a").trash("f.txt");
            h.wait_gate(&gate).await;
            assert!(h.remote("a").is_trashed(&id));
            assert_ne!(
                h.view("a").unwrap().state.convergence,
                Convergence::Confirmed
            );
            assert_ne!(
                h.engine.synchronization_view().state.convergence,
                Convergence::Confirmed
            );
            assert!(h
                .inventory("a")
                .iter()
                .flat_map(|s| &s.pending_operations)
                .any(|p| p.state == crate::inventory::models::OperationState::Running));
            gate.release();
            h.converge("a").await;
            h.finish().await;
        },
    )
    .await;
}

#[tokio::test]
async fn simultaneous_held_uploads_do_not_confirm_either_account_suite_extended() {
    let h = Scenario::new("f1-simultaneous")
        .account("a", Seed::new().local_file("base.txt", b"a"))
        .account("b", Seed::new().local_file("base.txt", b"b"))
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    h.converge("b").await;
    let a = Gate::new();
    let b = Gate::new();
    for (label, gate) in [("a", &a), ("b", &b)] {
        h.inject(
            label,
            Endpoint::UploadChunk,
            Fault::HoldAfterApply(gate.clone()),
            Some(1),
        );
        h.local(label).write("new.txt", label.as_bytes());
    }
    h.wait_gate(&a).await;
    h.wait_gate(&b).await;
    for label in ["a", "b"] {
        assert_ne!(
            h.view(label).unwrap().state.convergence,
            Convergence::Confirmed
        );
        assert!(!h.data_converged(label));
    }
    assert_ne!(
        h.engine.synchronization_view().state.convergence,
        Convergence::Confirmed
    );
    a.release();
    h.converge("a").await;
    assert_ne!(
        h.view("b").unwrap().state.convergence,
        Convergence::Confirmed
    );
    assert_ne!(
        h.engine.synchronization_view().state.convergence,
        Convergence::Confirmed
    );
    b.release();
    h.converge("b").await;
    h.finish().await;
}

/// Durable conflicts survive restart, remain account-scoped and retire only with proof.
#[tokio::test]
async fn conflict_counts_survive_restart_and_retire_after_resolution_suite_extended() {
    use crate::conflicts::{ConflictChoice, ResolveConflictRequest};
    let mut h = Scenario::new("f3-restart-resolution")
        .account(
            "a",
            Seed::new()
                .local_file("f.txt", b"base")
                .local_file("g.txt", b"base"),
        )
        .account("b", Seed::new().local_file("safe.txt", b"safe"))
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    h.converge("b").await;
    for path in ["f.txt", "g.txt"] {
        h.local("a").write(path, b"local edit");
        h.remote("a")
            .modify(&h.remote_id("a", path), b"remote edit");
    }
    h.wait_until("two durable conflicts", |h| {
        h.unresolved_conflicts("a").len() == 2
    })
    .await;
    h.observe_cycles("a", 2).await;
    assert_eq!(h.view("a").unwrap().state.attention.conflicts, 2);
    assert_eq!(h.view("b").unwrap().state.attention.conflicts, 0);
    assert_eq!(
        h.view("b").unwrap().state.convergence,
        Convergence::Confirmed
    );
    assert_ne!(
        h.engine.synchronization_view().state.convergence,
        Convergence::Confirmed
    );
    h.restart_engine().await;
    h.observe_cycles("a", 2).await;
    assert_eq!(h.unresolved_conflicts("a").len(), 2);
    assert_eq!(h.view("a").unwrap().state.attention.conflicts, 2);
    let account = h.acct("a").account.id.clone();
    let conflict = h
        .engine
        .list_conflicts(account.clone())
        .await
        .unwrap()
        .into_iter()
        .find(|c| c.local_path.as_ref().is_some_and(|p| p.ends_with("f.txt")))
        .unwrap();
    h.engine
        .resolve_conflict(ResolveConflictRequest {
            account_id: account,
            conflict_id: conflict.id,
            expected_revision: conflict.revision,
            choice: ConflictChoice::KeepLocal,
        })
        .await
        .unwrap();
    h.wait_until("manual resolution preserves selected content", |h| {
        h.remote("a").read(&h.remote_id("a", "f.txt")) == b"local edit"
            && h.unresolved_conflicts("a") == ["g.txt"]
    })
    .await;
    // Equivalent new observations can retire the remaining conflict without consent to overwrite.
    h.remote("a")
        .modify(&h.remote_id("a", "g.txt"), b"local edit");
    h.converge("a").await;
    h.converge("b").await;
    assert!(h.unresolved_conflicts("a").is_empty());
    assert_eq!(h.view("a").unwrap().state.attention.conflicts, 0);
    assert_eq!(h.local("a").read("f.txt"), b"local edit");
    assert_eq!(h.local("b").read("safe.txt"), b"safe");
    h.finish().await;
}

#[tokio::test]
async fn nested_directory_trash_progresses_across_tombstones_restart_and_lost_response_suite_extended(
) {
    super::super::run_isolated_trash_test(
        concat!(module_path!(), "::nested_directory_trash_progresses_across_tombstones_restart_and_lost_response_suite_extended"),
        async {
            for remote_origin in [false, true] {
                let mut h = established(
                    Seed::new().local_file("d/sub/x.txt", b"x").local_file("d/sub/y.txt", b"y"),
                    Mode::TrashPropagation,
                ).await;
                let directory = h.remote_id("a", "d");
                let sub = h.remote_id("a", "d/sub");
                let x = h.remote_id("a", "d/sub/x.txt");
                let y = h.remote_id("a", "d/sub/y.txt");
                for (path, id) in [("d/sub/x.txt", &x), ("d/sub/y.txt", &y)] {
                    if remote_origin { h.remote("a").trash(id); } else { h.local("a").trash(path); }
                    h.converge("a").await;
                }
                h.restart_engine().await;
                if remote_origin {
                    h.remote("a").trash(&sub);
                } else {
                    h.inject_for("a", Endpoint::Update, &sub, Fault::DropAfterApply, Some(1));
                    h.local("a").trash("d/sub");
                    h.wait_until("subdirectory effect with a lost response", |h| h.remote("a").is_trashed(&sub)).await;
                    h.crash_engine().await;
                }
                h.converge("a").await;
                if remote_origin { h.remote("a").trash(&directory); } else { h.local("a").trash("d"); }
                h.converge("a").await;
                for id in [&directory, &sub, &x, &y] { assert!(h.remote("a").is_trashed(id)); }
                assert!(h.local("a").tree().is_empty());
                assert_eq!(h.inventory("a").len(), 4, "history must remain persisted");
                assert!(h.inventory("a").iter().all(|s| s.confirmed_trash_tombstone()));
                h.finish().await;
            }
        },
    ).await;
}

#[tokio::test]
async fn a_new_remote_descendant_blocks_parent_trash_despite_old_tombstones_suite_regular() {
    super::super::run_isolated_trash_test(
        concat!(
            module_path!(),
            "::a_new_remote_descendant_blocks_parent_trash_despite_old_tombstones_suite_regular"
        ),
        async {
            let h = established(
                Seed::new().local_file("d/old.txt", b"protected old"),
                Mode::TrashPropagation,
            )
            .await;
            let directory = h.remote_id("a", "d");
            let old = h.remote_id("a", "d/old.txt");
            h.local("a").trash("d/old.txt");
            h.converge("a").await;
            let gate = Gate::new();
            h.inject(
                "a",
                Endpoint::Changes,
                Fault::HoldAfterApply(gate.clone()),
                Some(1),
            );
            h.refresh("a").await;
            h.wait_gate(&gate).await;
            h.local("a").trash("d");
            let new = h
                .remote("a")
                .create_file(&directory, "new.txt", b"new remote data");
            gate.release();
            h.settle("a").await;
            assert!(!h.remote("a").is_trashed(&directory));
            assert!(!h.remote("a").is_trashed(&new));
            assert_eq!(h.remote("a").read(&new), b"new remote data");
            assert!(h.remote("a").is_trashed(&old));
            assert!(!h.converged("a"));
            h.finish().await;
        },
    )
    .await;
}

/// Hold an old source response and, if it started, the original read-only parent
/// probe. Then change the parent on both replicas and hold the child's applied
/// upload before its receipt. A verified parent change must already have retired
/// obsolete descendant work; waiting for a later queue seal would deadlock here.
#[tokio::test]
async fn gated_parent_change_during_creation_retires_obsolete_work_suite_regular() {
    for workers in [1, 2, 4] {
        let h = Scenario::new("gated-parent-change")
            .concurrency(workers)
            .account("a", Seed::new().local_file("A/one.txt", b"one"))
            .launch(Mode::Plain)
            .await;
        h.converge("a").await;
        let parent = h.remote_id("a", "A");
        let original = h.remote_id("a", "A/one.txt");
        let source = Gate::new();
        let probe = Gate::new();
        let upload = Gate::new();
        h.inject(
            "a",
            Endpoint::Changes,
            Fault::HoldAfterApply(source.clone()),
            Some(1),
        );
        h.inject_for(
            "a",
            Endpoint::Metadata,
            &parent,
            Fault::Hold(probe.clone()),
            Some(1),
        );
        h.inject(
            "a",
            Endpoint::UploadChunk,
            Fault::HoldAfterApply(upload.clone()),
            Some(1),
        );
        h.refresh("a").await;
        h.wait_gate(&source).await;
        h.local("a").write("A/two.txt", b"two");
        h.wait_until(
            "local evidence includes the child under the old parent",
            |h| {
                h.status("a")
                    .and_then(|s| s.work.local)
                    .is_some_and(|s| s.items >= 3)
            },
        )
        .await;
        h.remote("a").rename(&parent, "B");
        h.local("a").rename("A", "B");
        source.release();
        if probe.arrivals() == 0 {
            probe.release();
        }
        h.wait_gate(&upload).await;
        assert_eq!(h.remote_id("a", "B"), parent);
        assert_eq!(h.remote_id("a", "B/one.txt"), original);
        assert!(
            h.status("a")
                .and_then(|s| s.pending)
                .is_none_or(|pending| pending
                    .item
                    .local_path
                    .is_none_or(|path| !path.starts_with("A"))),
            "verified parent change must invalidate obsolete child work before the upload receipt"
        );
        assert_ne!(
            h.view("a").unwrap().state.convergence,
            Convergence::Confirmed
        );
        assert_eq!(h.local("a").read("B/two.txt"), b"two");
        assert_eq!(h.remote("a").read(&h.remote_id("a", "B/two.txt")), b"two");
        probe.release();
        upload.release();
        h.converge("a").await;
        assert_eq!(h.inventory("a").len(), 3);
        assert!(h.stale_pending("a").is_none());
        h.finish().await;
    }
}
