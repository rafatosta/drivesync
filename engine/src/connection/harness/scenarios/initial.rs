//! Initial synchronization scenarios.
use super::{super::*, bytes};
use crate::conflicts::{ConflictChoice, ResolveConflictRequest};

const CHUNK: usize = 256 * 1024;

fn sizes() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("sizes/empty.bin", Vec::new()),
        ("sizes/one.bin", bytes(1, 1)),
        ("sizes/small.txt", b"small text\n".to_vec()),
        ("sizes/chunk.bin", bytes(2, CHUNK)),
        ("sizes/chunk-plus-one.bin", bytes(3, CHUNK + 1)),
        ("sizes/multi-chunk.bin", bytes(4, 2 * CHUNK + 4097)),
    ]
}

#[tokio::test]
async fn empty_local_and_remote_converge_without_any_effect_suite_regular() {
    let h = Scenario::new("empty")
        .account("a", Seed::new())
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    assert!(h.api_mutations("a").is_empty());
    assert!(h.local("a").tree().is_empty());
    h.finish().await;
}

#[tokio::test]
async fn remote_only_files_of_every_size_are_downloaded_suite_regular() {
    let mut seed = Seed::new();
    for (path, content) in sizes() {
        seed = seed.remote_file(path, &content);
    }
    let h = Scenario::new("remote-only")
        .account("a", seed)
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    for (path, content) in sizes() {
        assert_eq!(h.local("a").read(path), content, "{path}");
    }
    assert!(
        h.api_mutations("a").is_empty(),
        "download must not mutate the provider"
    );
    h.finish().await;
}

#[tokio::test]
async fn local_only_files_of_every_size_are_uploaded_suite_regular() {
    let mut seed = Seed::new();
    for (path, content) in sizes() {
        seed = seed.local_file(path, &content);
    }
    let h = Scenario::new("local-only")
        .account("a", seed)
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    let remote = h.remote("a");
    for (path, content) in sizes() {
        let (dir, name) = path.rsplit_once('/').unwrap();
        let dir = remote
            .find(&h.remote_root("a"), dir)
            .expect("remote directory");
        let id = remote.find(&dir, name).expect(path);
        assert_eq!(remote.read(&id), content, "{path}");
    }
    h.finish().await;
}

#[tokio::test]
async fn nested_directories_are_created_in_both_directions_suite_regular() {
    let h = Scenario::new("nested")
        .account(
            "a",
            Seed::new()
                .local_file("l1/l2/l3/deep-local.txt", b"local deep")
                .local_dir("l1/empty-local")
                .remote_file("r1/r2/r3/deep-remote.txt", b"remote deep")
                .remote_dir("r1/empty-remote"),
        )
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    assert_eq!(
        h.local("a").read("r1/r2/r3/deep-remote.txt"),
        b"remote deep"
    );
    assert!(h.local("a").path("r1/empty-remote").is_dir());
    let remote = h.remote("a");
    let mut dir = h.remote_root("a");
    for part in ["l1", "l2", "l3"] {
        dir = remote.find(&dir, part).expect(part);
    }
    assert_eq!(
        remote.read(&remote.find(&dir, "deep-local.txt").unwrap()),
        b"local deep"
    );
    h.finish().await;
}

#[tokio::test]
async fn disjoint_files_on_both_sides_are_merged_suite_regular() {
    let h = Scenario::new("disjoint")
        .account(
            "a",
            Seed::new()
                .local_file("only-local.txt", b"L")
                .remote_file("only-remote.txt", b"R"),
        )
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    assert_eq!(h.local("a").read("only-remote.txt"), b"R");
    assert!(h
        .remote("a")
        .find(&h.remote_root("a"), "only-local.txt")
        .is_some());
    h.finish().await;
}

#[tokio::test]
async fn equivalent_files_on_both_sides_are_associated_only_when_authorized_suite_regular() {
    let seed = || {
        Seed::new()
            .local_file("same.txt", b"identical")
            .remote_file("same.txt", b"identical")
    };
    let h = Scenario::new("association")
        .account("a", seed())
        .launch(Mode::InitialAssociation)
        .await;
    h.converge("a").await;
    assert!(
        h.api_mutations("a").is_empty(),
        "association must not transfer equivalent files"
    );
    assert_eq!(h.remote("a").tree(&h.remote_root("a")).len(), 1);
    h.finish().await;
}

/// An unrelated creation is deferred; it cannot cancel an existing remote transfer.
#[tokio::test]
async fn initial_remote_pass_defers_independent_local_work_suite_extended() {
    let mut h = Scenario::new("initial-remote-priority")
        .account("a", Seed::new().remote_file("remote.bin", b"remote"))
        .prepare()
        .await;
    let gate = Gate::new();
    h.inject("a", Endpoint::Download, Fault::Hold(gate.clone()), Some(1));
    h.start("a", Mode::Plain).await;
    h.wait_gate(&gate).await;
    h.local("a").write("independent.txt", b"local");
    h.observe_cycles("a", 3).await;
    assert!(!h.remote_has("a", "independent.txt"));
    assert!(!h.local("a").exists("remote.bin"));
    assert_eq!(gate.arrivals(), 1);
    gate.release();
    h.converge("a").await;
    assert_eq!(h.local("a").read("remote.bin"), b"remote");
    assert!(h.remote_has("a", "independent.txt"));
    h.finish().await;
}

/// The old GET stays held until the renamed tree has converged. Releasing it afterward
/// must not recreate the old path or duplicate any remote identity.
#[tokio::test]
async fn initial_download_replans_a_renamed_parent_before_old_response_suite_extended() {
    let mut h = Scenario::new("initial-parent-rename")
        .account(
            "a",
            Seed::new().remote_file("original/file.bin", b"payload"),
        )
        .prepare()
        .await;
    let parent = h.remote_id("a", "original");
    let child = h.remote_id("a", "original/file.bin");
    let gate = Gate::new();
    h.inject("a", Endpoint::Download, Fault::Hold(gate.clone()), Some(1));
    h.start("a", Mode::Plain).await;
    h.wait_gate(&gate).await;
    assert!(h.local("a").exists("original"));
    // More unrelated entries than the functional queue can hold must not stall collection.
    for n in 0..40 {
        h.local("a")
            .write(&format!("independent-{n}.txt"), b"local");
    }
    h.wait_until(
        "the local source observes the larger scope while GET is held",
        |h| {
            h.status("a")
                .and_then(|s| s.work.local)
                .is_some_and(|s| s.items >= 41)
        },
    )
    .await;
    h.local("a").rename("original", "renamed");
    h.converge("a").await;
    assert!(!gate.is_released());
    assert_eq!(h.local("a").read("renamed/file.bin"), b"payload");
    assert_eq!(h.remote_id("a", "renamed"), parent);
    assert_eq!(h.remote_id("a", "renamed/file.bin"), child);
    gate.release();
    h.observe_cycles("a", 2).await;
    h.converge("a").await;
    assert!(!h.local("a").exists("original"));
    h.finish().await;
}

#[tokio::test]
async fn initial_download_follows_a_move_into_a_new_local_parent_suite_extended() {
    let mut h = Scenario::new("initial-parent-move")
        .account("a", Seed::new().remote_file("source/file.bin", b"payload"))
        .prepare()
        .await;
    let parent = h.remote_id("a", "source");
    let child = h.remote_id("a", "source/file.bin");
    let gate = Gate::new();
    h.inject("a", Endpoint::Download, Fault::Hold(gate.clone()), Some(1));
    h.start("a", Mode::Plain).await;
    h.wait_gate(&gate).await;
    h.local("a").rename("source", "new/source");
    h.converge("a").await;
    assert_eq!(h.local("a").read("new/source/file.bin"), b"payload");
    assert_eq!(h.remote_id("a", "new/source"), parent);
    assert_eq!(h.remote_id("a", "new/source/file.bin"), child);
    gate.release();
    h.observe_cycles("a", 2).await;
    h.converge("a").await;
    assert!(!h.local("a").exists("source"));
    h.finish().await;
}

#[tokio::test]
async fn initial_download_never_overwrites_a_new_local_occupant_suite_extended() {
    let mut h = Scenario::new("initial-local-occupant")
        .account("a", Seed::new().remote_file("file.bin", b"remote"))
        .prepare()
        .await;
    let remote = h.remote_id("a", "file.bin");
    let gate = Gate::new();
    h.inject("a", Endpoint::Download, Fault::Hold(gate.clone()), Some(1));
    h.start("a", Mode::Plain).await;
    h.wait_gate(&gate).await;
    h.local("a").write("file.bin", b"user edit");
    h.wait_until(
        "a persisted conflict before releasing obsolete media",
        |h| !h.unresolved_conflicts("a").is_empty(),
    )
    .await;
    assert_eq!(h.local("a").read("file.bin"), b"user edit");
    assert_eq!(h.remote("a").read(&remote), b"remote");
    gate.release();
    h.observe_cycles("a", 2).await;
    assert_eq!(h.local("a").read("file.bin"), b"user edit");
    assert_eq!(h.remote("a").read(&remote), b"remote");
    assert!(!h.converged("a"));
    let persisted = h
        .inventory("a")
        .into_iter()
        .find(|s| {
            s.identity
                .remote_id
                .as_ref()
                .is_some_and(|id| id.0 == remote)
        })
        .unwrap();
    assert_eq!(
        persisted.baseline.state,
        crate::inventory::models::BaselineState::NeverSynced,
        "a collision cannot establish a synchronized baseline"
    );
    assert!(persisted.prior_conflict.is_some_and(|c| !c.resolved));
    h.restart_engine().await;
    h.wait_until("the collision remains visible after restart", |h| {
        !h.unresolved_conflicts("a").is_empty()
    })
    .await;
    assert_eq!(h.local("a").read("file.bin"), b"user edit");
    assert_eq!(h.remote("a").read(&remote), b"remote");
    let account = h.acct("a").account.id.clone();
    let conflict = h
        .engine
        .list_conflicts(account.clone())
        .await
        .unwrap()
        .into_iter()
        .next()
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
    h.converge("a").await;
    assert_eq!(h.remote("a").read(&remote), b"user edit");
    assert_eq!(h.remote_id("a", "file.bin"), remote);
    h.finish().await;
}

#[tokio::test]
async fn initial_parent_trash_preserves_unseen_children_and_releases_independent_work_suite_extended(
) {
    super::super::run_isolated_trash_test(concat!(module_path!(), "::initial_parent_trash_preserves_unseen_children_and_releases_independent_work_suite_extended"), async {
        let mut h = Scenario::new("initial-parent-trash")
            .account("a", Seed::new().remote_file("folder/unseen.bin", b"remote"))
            .prepare().await;
        let folder = h.remote_id("a", "folder");
        let child = h.remote_id("a", "folder/unseen.bin");
        let gate = Gate::new();
        h.inject("a", Endpoint::Download, Fault::Hold(gate.clone()), Some(1));
        h.start("a", Mode::TrashPropagation).await;
        h.wait_gate(&gate).await;
        h.local("a").trash("folder");
        h.local("a").write("independent.txt", b"local");
        h.wait_until("unsafe tree removal attention and independent local progress", |h| {
            h.blocker("a") == Some(crate::SynchronizationIssueKind::TrashRefused)
                && h.remote_has("a", "independent.txt")
        }).await;
        assert!(!h.remote("a").is_trashed(&folder));
        assert!(!h.remote("a").is_trashed(&child));
        assert!(!h.local("a").exists("folder"));
        gate.release();
        h.observe_cycles("a", 2).await;
        assert!(!h.local("a").exists("folder"));
        assert_eq!(h.remote("a").read(&child), b"remote");
        assert!(!h.converged("a"));
        h.finish().await;
    }).await;
}

/// A definitive refusal is attention, not an endless first-pass barrier for unrelated work.
#[tokio::test]
async fn initial_download_refusal_releases_independent_uploads_suite_extended() {
    let mut h = Scenario::new("initial-download-refusal")
        .account(
            "a",
            Seed::new()
                .remote_file("remote.bin", b"remote")
                .local_file("local.txt", b"local"),
        )
        .prepare()
        .await;
    h.inject("a", Endpoint::Download, Fault::Status(403), None);
    h.start("a", Mode::Plain).await;
    h.wait_until("local progress despite a refused download", |h| {
        h.remote_has("a", "local.txt")
    })
    .await;
    assert!(!h.local("a").exists("remote.bin"));
    assert_eq!(
        h.remote("a").read(&h.remote_id("a", "remote.bin")),
        b"remote"
    );
    assert!(!h.converged("a"));
    h.clear_faults();
    h.restart_engine().await;
    h.converge("a").await;
    h.finish().await;
}

/// Run unchanged against native roots and a separately granted Document Portal root.
#[tokio::test]
async fn filesystem_initial_modes_publish_and_reopen_safely_suite_regular() {
    use crate::placeholder::Placeholder;
    for mode in [Mode::Plain, Mode::OnDemand] {
        let mut h = Scenario::new("filesystem-initial")
            .concurrency(4)
            .account(
                "a",
                Seed::new()
                    .remote_dir("empty")
                    .remote_file("nested/empty.bin", b"")
                    .remote_file("nested/content.bin", &bytes(9, CHUNK + 1))
                    .native_file("nested/document", "application/vnd.google-apps.document"),
            )
            .launch(mode)
            .await;
        h.converge("a").await;
        assert!(h.local("a").path("empty").is_dir());
        assert!(h
            .engine
            .synchronization_failure_details(&h.acct("a").account.id)
            .is_empty());
        eprintln!(
            "filesystem root birth_ns={:?}",
            crate::models::birth_ns(&std::fs::metadata(&h.local("a").root).unwrap())
        );
        for name in ["nested/empty.bin", "nested/content.bin"] {
            if mode == Mode::OnDemand {
                let placeholder =
                    Placeholder::decode(&h.local("a").read(&format!("{name}.dsync"))).unwrap();
                h.engine
                    .materialize(
                        h.acct("a").account.id.clone(),
                        placeholder.identity().item_id.clone(),
                    )
                    .await
                    .unwrap();
            }
        }
        h.converge("a").await;
        assert_eq!(h.local("a").read("nested/empty.bin"), b"");
        assert_eq!(h.local("a").read("nested/content.bin"), bytes(9, CHUNK + 1));
        let reference = h.local("a").read("nested/document.dsgdoc");
        h.restart_engine().await;
        h.converge("a").await;
        assert_eq!(h.local("a").read("nested/document.dsgdoc"), reference);
        assert!(h.api_mutations("a").is_empty());
        h.finish().await;
    }
}
