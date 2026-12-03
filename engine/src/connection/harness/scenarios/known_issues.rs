//! Reproductions of Engine behavior that contradicts its documented guarantees.
//!
//! These are findings for the stability audit, not corrections: each test states the behavior
//! the Engine should have and is ignored because it fails today. Run them on demand:
//! `cargo test -p drivesync-engine --lib harness::scenarios::known_issues -- --ignored`.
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

/// F2 (see docs/ENGINE_TEST_HARNESS.md): emptying a synchronized directory
/// leaves tombstones of its children, which keep the directory from ever being trashed.
/// This test records the behavior that exists today: held back, nothing lost, not "converged".
#[tokio::test]
async fn emptied_directory_trash_is_held_back_by_child_tombstones_suite_regular() {
    super::super::run_isolated_trash_test(
        concat!(
            module_path!(),
            "::emptied_directory_trash_is_held_back_by_child_tombstones_suite_regular"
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
            h.local("a").trash("d");
            h.wait_until("the Engine surfaces the held-back directory", |h| {
                h.view_pending("a") > 0
            })
            .await;
            assert!(
                !h.remote("a").is_trashed(&h.remote_id("a", "d")),
                "the directory must not be trashed remotely"
            );
            assert!(!h.converged("a"));
            h.finish().await;
        },
    )
    .await;
}

/// Desired behavior for F2; fails today.
#[tokio::test]
#[ignore = "known Engine issue F2: directory trash is deferred forever once children were synchronized"]
async fn emptied_directory_trash_should_converge() {
    super::super::run_isolated_trash_test(
        concat!(module_path!(), "::emptied_directory_trash_should_converge"),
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
#[ignore = "known Engine issue F1: convergence is published as Confirmed while an upload is in flight"]
async fn published_convergence_is_withdrawn_while_an_upload_is_in_flight() {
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
    gate.release();
    assert!(running, "the upload must be in flight");
    assert_ne!(
        view.state.convergence,
        Convergence::Confirmed,
        "published {:?}",
        view.state
    );
    h.finish().await;
}

/// F3: an unresolved conflict, with different content on each side, is published as converged.
#[tokio::test]
#[ignore = "known Engine issue F3: convergence is published as Confirmed during an unresolved conflict"]
async fn published_convergence_is_withdrawn_during_an_unresolved_conflict() {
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
/// published pending item for the pre-rename path forever, although the data converged. The race
/// is rare, so this reproduction repeats the uncontrolled interleaving until it appears.
#[tokio::test]
#[ignore = "known Engine issue F4: stale pending item for a pre-rename path blocks the convergence proof"]
async fn a_concurrent_rename_and_addition_leaves_no_stale_pending_item() {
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

/// F5: a connection lost before the provider applied the upload start is never resolved; the
/// Engine retries recovery every 15 s forever although the provider holds no trace of the item.
#[tokio::test]
#[ignore = "known Engine issue F5: a lost upload start is never recovered"]
async fn a_lost_upload_start_should_recover_and_converge() {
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
