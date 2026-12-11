//! Content conflicts remain reviewable; remote name collisions resolve without user input.
//!
//! Content-conflict tests retain both versions and publish a stable blocker; duplicate-name tests
//! check distinct remote identities, preserved contents and confirmed automatic convergence.
use super::super::*;
use crate::SynchronizationIssueKind as Issue;

/// The conflicting state must be at rest and must not be mistaken for convergence.
async fn assert_held(h: &Harness) {
    h.settle("a").await;
    assert!(
        !h.converged("a"),
        "an unresolved difference was reported as converged\n{}",
        h.dump()
    );
    let before = h.api_mutations("a").len();
    h.observe_cycles("a", 3).await;
    assert_eq!(
        h.api_mutations("a").len(),
        before,
        "the Engine kept acting on a held-back item"
    );
}

#[tokio::test]
async fn same_file_modified_on_both_sides_keeps_both_versions_suite_regular() {
    let h = Scenario::new("both-modified")
        .account("a", Seed::new().local_file("f.txt", b"base"))
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    let id = h.remote_id("a", "f.txt");
    h.note("local and remote both rewrite f.txt");
    h.local("a").write("f.txt", b"local edit");
    h.remote("a").modify(&id, b"remote edit");
    assert_held(&h).await;
    assert_eq!(h.local("a").read("f.txt"), b"local edit");
    assert_eq!(h.remote("a").read(&id), b"remote edit");
    assert_eq!(h.unresolved_conflicts("a"), ["f.txt"]);
    h.wait_until("the conflict blocker is published", |h| {
        h.blocker("a") == Some(Issue::Conflict)
    })
    .await;
    h.finish().await;
}

#[tokio::test]
async fn local_trash_versus_remote_modification_keeps_the_remote_edit_suite_regular() {
    super::super::run_isolated_trash_test(
        concat!(
            module_path!(),
            "::local_trash_versus_remote_modification_keeps_the_remote_edit_suite_regular"
        ),
        async {
            let h = Scenario::new("trash-vs-modify")
                .account("a", Seed::new().local_file("f.txt", b"base"))
                .launch(Mode::TrashPropagation)
                .await;
            h.converge("a").await;
            let id = h.remote_id("a", "f.txt");
            h.note("local trashes f.txt while the remote edits it");
            h.local("a").trash("f.txt");
            h.remote("a").modify(&id, b"remote edit");
            assert_held(&h).await;
            assert!(
                !h.remote("a").is_trashed(&id),
                "the edited remote file must not be trashed"
            );
            assert_eq!(h.remote("a").read(&id), b"remote edit");
            assert!(
                h.in_local_trash("a", "f.txt", b"base"),
                "the local copy stays recoverable"
            );
            assert_eq!(h.unresolved_conflicts("a"), ["f.txt"]);
            h.finish().await;
        },
    )
    .await;
}

#[tokio::test]
async fn local_modification_versus_remote_trash_keeps_the_local_edit_suite_regular() {
    let h = Scenario::new("modify-vs-trash")
        .account("a", Seed::new().local_file("f.txt", b"base"))
        .launch(Mode::TrashPropagation)
        .await;
    h.converge("a").await;
    let id = h.remote_id("a", "f.txt");
    h.note("local edits f.txt while the remote trashes it");
    h.local("a").write("f.txt", b"local edit");
    h.remote("a").trash(&id);
    assert_held(&h).await;
    assert_eq!(
        h.local("a").read("f.txt"),
        b"local edit",
        "the local edit must not be removed"
    );
    assert!(
        h.remote("a").is_trashed(&id) && h.remote("a").read(&id) == b"base",
        "the trashed remote item stays as it was"
    );
    assert_eq!(h.unresolved_conflicts("a"), ["f.txt"]);
    h.finish().await;
}

#[tokio::test]
async fn name_collision_between_new_items_keeps_both_after_convergence_suite_regular() {
    let h = Scenario::new("collision-later")
        .account("a", Seed::new().local_file("base.txt", b"base"))
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    h.note("both sides create x.txt with different content");
    h.local("a").write("x.txt", b"local x");
    let remote_id = h
        .remote("a")
        .create_file(&h.remote_root("a"), "x.txt", b"remote x!");
    assert_held(&h).await;
    assert_eq!(h.local("a").read("x.txt"), b"local x");
    assert_eq!(h.remote("a").read(&remote_id), b"remote x!");
    assert_eq!(
        h.remote("a").tree(&h.remote_root("a")).len(),
        2,
        "no extra remote copy may appear"
    );
    assert_eq!(h.unresolved_conflicts("a"), ["x.txt"]);
    h.finish().await;
}

#[tokio::test]
async fn name_collision_at_initial_synchronization_keeps_both_suite_regular() {
    let h = Scenario::new("collision-initial")
        .account(
            "a",
            Seed::new()
                .local_file("x.txt", b"local x")
                .remote_file("x.txt", b"remote x!"),
        )
        .launch(Mode::Plain)
        .await;
    assert_held(&h).await;
    assert_eq!(h.local("a").read("x.txt"), b"local x");
    assert_eq!(h.remote("a").read(&h.remote_id("a", "x.txt")), b"remote x!");
    assert_eq!(h.unresolved_conflicts("a"), ["x.txt"]);
    h.finish().await;
}

#[tokio::test]
async fn duplicate_remote_names_are_renamed_and_projected_individually_suite_regular() {
    let h = Scenario::new("duplicates")
        .account(
            "a",
            Seed::new()
                .remote_file("dup.txt", b"first")
                .remote_file("dup.txt", b"second one")
                .remote_file("fine.txt", b"fine"),
        )
        .launch(Mode::Plain)
        .await;
    let original_ids: std::collections::BTreeSet<_> = h
        .remote("a")
        .children(&h.remote_root("a"))
        .into_iter()
        .filter(|(name, _)| name == "dup.txt")
        .map(|(_, id)| id)
        .collect();
    h.converge("a").await;
    assert_eq!(
        h.local("a").read("fine.txt"),
        b"fine",
        "unambiguous siblings still synchronize"
    );
    let first = h.local("a").read("dup.txt");
    let second = h.local("a").read("dup (1).txt");
    assert_ne!(first, second, "both distinct remote contents must survive");
    assert!(first == b"first" || second == b"first");
    assert!(first == b"second one" || second == b"second one");
    let remote_items = h.remote("a").children(&h.remote_root("a"));
    let resulting_ids: std::collections::BTreeSet<_> = remote_items
        .iter()
        .filter(|(name, _)| name == "dup.txt" || name == "dup (1).txt")
        .map(|(_, id)| id.clone())
        .collect();
    assert_eq!(resulting_ids, original_ids, "renames preserve remote IDs");
    assert_eq!(
        remote_items
            .iter()
            .filter(|(name, _)| name == "dup.txt")
            .count(),
        1
    );
    assert_eq!(
        remote_items
            .iter()
            .filter(|(name, _)| name == "dup (1).txt")
            .count(),
        1
    );
    assert_eq!(h.blocker("a"), None);
    h.finish().await;
}

#[tokio::test]
async fn remote_duplicates_without_local_paths_converge_in_both_modes_suite_regular() {
    for mode in [Mode::Plain, Mode::OnDemand] {
        let h = Scenario::new("unprojected-duplicates")
            .with_timeout(std::time::Duration::from_secs(30))
            .account(
                "a",
                Seed::new()
                    .remote_file("dup.bin", b"first")
                    .remote_file("dup.bin", b"second")
                    .native_file("Document", "application/vnd.google-apps.document")
                    .native_file("Document", "application/vnd.google-apps.document"),
            )
            .launch(mode)
            .await;
        let before: std::collections::BTreeSet<_> = h
            .remote("a")
            .children(&h.remote_root("a"))
            .into_iter()
            .map(|(_, id)| id)
            .collect();
        h.converge("a").await;
        let after = h.remote("a").children(&h.remote_root("a"));
        assert_eq!(
            after
                .iter()
                .map(|(_, id)| id.clone())
                .collect::<std::collections::BTreeSet<_>>(),
            before
        );
        for name in ["dup.bin", "dup (1).bin", "Document", "Document (1)"] {
            assert!(after.iter().any(|(actual, _)| actual == name), "{after:?}");
        }
        h.finish().await;
    }
}

#[tokio::test]
async fn a_duplicate_created_after_convergence_keeps_its_association_suite_regular() {
    let h = Scenario::new("duplicate-later")
        .account("a", Seed::new().remote_file("dup.txt", b"first"))
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    let inode = h.local("a").inode("dup.txt");
    let original_id = h.remote_id("a", "dup.txt");
    let new_id = h
        .remote("a")
        .create_file(&h.remote_root("a"), "dup.txt", b"second one");
    h.converge("a").await;
    assert_eq!(h.local("a").read("dup.txt"), b"first");
    assert_eq!(h.local("a").read("dup (1).txt"), b"second one");
    assert_eq!(
        h.local("a").inode("dup.txt"),
        inode,
        "the original replica must not be replaced"
    );
    let resulting_ids: std::collections::BTreeSet<_> = h
        .remote("a")
        .children(&h.remote_root("a"))
        .into_iter()
        .filter(|(name, _)| name == "dup.txt" || name == "dup (1).txt")
        .map(|(_, id)| id)
        .collect();
    assert_eq!(resulting_ids, [original_id, new_id].into_iter().collect());
    assert_eq!(h.blocker("a"), None);
    h.finish().await;
}

#[tokio::test]
async fn three_remote_duplicates_receive_distinct_sequential_suffixes_suite_regular() {
    let h = Scenario::new("three-remote-duplicates")
        .account(
            "a",
            Seed::new()
                .remote_file("report.pdf", b"one")
                .remote_file("report.pdf", b"two")
                .remote_file("report.pdf", b"three"),
        )
        .launch(Mode::Plain)
        .await;
    let original_ids: std::collections::BTreeSet<_> = h
        .remote("a")
        .children(&h.remote_root("a"))
        .into_iter()
        .filter(|(name, _)| name == "report.pdf")
        .map(|(_, id)| id)
        .collect();
    h.converge("a").await;
    let names = ["report.pdf", "report (1).pdf", "report (2).pdf"];
    let mut content = names
        .iter()
        .map(|name| h.local("a").read(name))
        .collect::<Vec<_>>();
    content.sort();
    assert_eq!(
        content,
        [b"one".to_vec(), b"three".to_vec(), b"two".to_vec()]
    );
    let remote_items = h.remote("a").children(&h.remote_root("a"));
    let resulting_ids: std::collections::BTreeSet<_> = remote_items
        .iter()
        .filter(|(name, _)| names.contains(&name.as_str()))
        .map(|(_, id)| id.clone())
        .collect();
    assert_eq!(resulting_ids, original_ids);
    for name in names {
        assert_eq!(remote_items.iter().filter(|(n, _)| n == name).count(), 1);
    }
    h.finish().await;
}

#[tokio::test]
async fn existing_suffixes_are_preserved_and_skipped_suite_regular() {
    let h = Scenario::new("duplicate-with-reserved-suffix")
        .account(
            "a",
            Seed::new()
                .remote_file("report.pdf", b"first")
                .remote_file("report.pdf", b"second")
                .remote_file("report (1).pdf", b"reserved"),
        )
        .launch(Mode::Plain)
        .await;
    let reserved_id = h
        .remote("a")
        .children(&h.remote_root("a"))
        .into_iter()
        .find(|(name, _)| name == "report (1).pdf")
        .unwrap()
        .1;
    h.converge("a").await;
    assert_eq!(h.local("a").read("report.pdf"), b"first");
    assert_eq!(h.local("a").read("report (1).pdf"), b"reserved");
    assert_eq!(h.local("a").read("report (2).pdf"), b"second");
    assert_eq!(h.remote_id("a", "report (1).pdf"), reserved_id);
    h.finish().await;
}

#[tokio::test]
async fn identical_remote_contents_still_keep_both_remote_identities_suite_regular() {
    let h = Scenario::new("identical-duplicate-content")
        .account(
            "a",
            Seed::new()
                .remote_file("same.bin", b"identical")
                .remote_file("same.bin", b"identical"),
        )
        .launch(Mode::Plain)
        .await;
    let original_ids: std::collections::BTreeSet<_> = h
        .remote("a")
        .children(&h.remote_root("a"))
        .into_iter()
        .filter(|(name, _)| name == "same.bin")
        .map(|(_, id)| id)
        .collect();
    h.converge("a").await;
    assert_eq!(h.local("a").read("same.bin"), b"identical");
    assert_eq!(h.local("a").read("same (1).bin"), b"identical");
    let resulting_ids: std::collections::BTreeSet<_> = h
        .remote("a")
        .children(&h.remote_root("a"))
        .into_iter()
        .filter(|(name, _)| name == "same.bin" || name == "same (1).bin")
        .map(|(_, id)| id)
        .collect();
    assert_eq!(resulting_ids, original_ids);
    h.finish().await;
}

#[tokio::test]
async fn local_directory_rename_and_remote_addition_inside_merge_suite_extended() {
    let h = Scenario::new("dir-rename-vs-add")
        .account("a", Seed::new().local_file("A/one.txt", b"1"))
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    h.note("local renames A to B while the remote adds two.txt inside A");
    h.local("a").rename("A", "B");
    h.remote("a")
        .create_file(&h.remote_id("a", "A"), "two.txt", b"2");
    h.converge("a").await;
    assert_eq!(
        (
            h.local("a").read("B/one.txt"),
            h.local("a").read("B/two.txt")
        ),
        (b"1".to_vec(), b"2".to_vec())
    );
    h.finish().await;
}

#[tokio::test]
async fn remote_directory_rename_and_local_addition_inside_merge_suite_extended() {
    let h = Scenario::new("remote-dir-rename-vs-add")
        .account("a", Seed::new().local_file("A/one.txt", b"1"))
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    h.note("remote renames A to B while the local side adds two.txt inside A");
    h.remote("a").rename(&h.remote_id("a", "A"), "B");
    h.local("a").write("A/two.txt", b"2");
    // Data outcome only: the published proof can stay Pending here (known issue F4).
    h.converge_data("a").await;
    assert_eq!(
        (
            h.local("a").read("B/one.txt"),
            h.local("a").read("B/two.txt")
        ),
        (b"1".to_vec(), b"2".to_vec())
    );
    h.finish().await;
}

#[tokio::test]
async fn held_old_remote_snapshot_interleaves_with_local_addition_and_remote_rename_suite_extended()
{
    let h = Scenario::new("held-old-snapshot-rename-add")
        .account("a", Seed::new().local_file("A/one.txt", b"1"))
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    let directory_id = h.remote_id("a", "A");
    let file_id = h.remote_id("a", "A/one.txt");

    let gate = Gate::new();
    h.inject(
        "a",
        Endpoint::Changes,
        Fault::HoldAfterApply(gate.clone()),
        Some(1),
    );
    h.wait_gate(&gate).await;
    assert_eq!(gate.arrivals(), 1);
    assert!(!gate.is_released());

    h.note("local: add A/two.txt while the old changes response is held");
    h.local("a").write("A/two.txt", b"2");
    h.wait_until(
        "new local evidence while the old remote response is held",
        |h| {
            h.status("a")
                .and_then(|s| s.work.local)
                .is_some_and(|scan| scan.items >= 3)
                && h.view("a").is_some_and(|view| {
                    view.state.convergence != crate::sync_view::Convergence::Confirmed
                })
        },
    )
    .await;

    h.note("remote: rename A to B before releasing the old changes response");
    h.remote("a").rename(&directory_id, "B");
    gate.release();
    assert!(gate.is_released());

    h.converge_data("a").await;
    h.settle("a").await;
    assert_eq!(h.local("a").read("B/one.txt"), b"1");
    assert_eq!(h.local("a").read("B/two.txt"), b"2");
    assert_eq!(h.remote_id("a", "B/one.txt"), file_id);
    assert_eq!(h.remote("a").read(&h.remote_id("a", "B/two.txt")), b"2");
    assert_eq!(h.inventory("a").len(), h.local("a").tree().len());
    h.converge("a").await;
    assert!(h.stale_pending("a").is_none());
    h.finish().await;
}

#[tokio::test]
async fn a_directory_moved_to_different_parents_on_each_side_is_held_back_suite_extended() {
    let h = Scenario::new("dir-moves")
        .account(
            "a",
            Seed::new()
                .local_file("X/f.txt", b"1")
                .local_dir("P")
                .local_dir("Q"),
        )
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    h.note("local moves X under P, the remote moves X under Q");
    h.local("a").rename("X", "P/X");
    h.remote("a")
        .move_to(&h.remote_id("a", "X"), &h.remote_id("a", "Q"));
    h.settle("a").await;
    assert!(!h.converged("a"));
    assert_eq!(h.local("a").read("P/X/f.txt"), b"1");
    assert_eq!(h.remote("a").read(&h.remote_id("a", "Q/X/f.txt")), b"1");
    h.wait_until("the conflict to be recorded", |h| {
        h.unresolved_conflicts("a") == ["X"]
    })
    .await;
    h.finish().await;
}

#[tokio::test]
async fn a_local_edit_of_a_read_only_remote_file_is_kept_and_not_uploaded_suite_regular() {
    let h = Scenario::new("read-only")
        .account("a", Seed::new().remote_file("ro.txt", b"original"))
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    let id = h.remote_id("a", "ro.txt");
    h.remote("a").set_read_only(&id);
    h.note("local edits a file the provider now marks read-only");
    h.local("a").write("ro.txt", b"local edit of read-only");
    h.wait_until("the edit to be held back", |h| h.blocker("a").is_some())
        .await;
    assert_held(&h).await;
    assert_eq!(h.local("a").read("ro.txt"), b"local edit of read-only");
    assert_eq!(h.remote("a").read(&id), b"original");
    assert!(
        h.api_mutations("a").is_empty(),
        "no write may be attempted without permission"
    );
    h.finish().await;
}

/// Hold old remote evidence while a local child is observed, then change its parent
/// and reuse the old path for another identity. Missing paths never prove old effects.
#[tokio::test]
async fn causal_rename_move_atomic_save_and_path_reuse_retire_only_obsolete_waits_suite_extended() {
    causal_path_reuse(false).await;
}

#[tokio::test]
async fn demand_intake_during_ancestor_moves_retires_queued_obsolete_plans_suite_extended() {
    causal_path_reuse(true).await;
}

async fn causal_path_reuse(demand: bool) {
    let seed = Seed::new().local_file("A/one.txt", b"one").local_dir("T");
    let seed = if demand {
        seed.remote_file("demand.bin", b"demand")
    } else {
        seed
    };
    let mut h = Scenario::new("f4-causal-path-reuse")
        .concurrency(if demand { 2 } else { 1 })
        .account("a", seed)
        .launch(if demand { Mode::OnDemand } else { Mode::Plain })
        .await;
    h.converge("a").await;
    let active_demand = if demand {
        let gate = Gate::new();
        h.inject("a", Endpoint::Download, Fault::Hold(gate.clone()), Some(1));
        let engine = h.engine.clone();
        let path = h.local("a").path("demand.bin.dsync");
        let request = tokio::spawn(async move { engine.materialize_path(path).await });
        h.wait_gate(&gate).await;
        Some((gate, request))
    } else {
        None
    };
    let directory = h.remote_id("a", "A");
    let original = h.remote_id("a", "A/one.txt");
    let gate = Gate::new();
    h.inject(
        "a",
        Endpoint::Changes,
        Fault::HoldAfterApply(gate.clone()),
        Some(1),
    );
    h.refresh("a").await;
    h.wait_gate(&gate).await;
    h.local("a").write_atomic("A/two.txt", b"two");
    // Superseded captures no longer create anonymous item waits. The causal
    // barrier is fresh local evidence and a withdrawn proof while R stays held.
    h.wait_until(
        "new local evidence with old remote response still held",
        |h| {
            h.status("a")
                .and_then(|s| s.work.local)
                .is_some_and(|scan| scan.items >= 4)
                && h.view("a").is_some_and(|view| {
                    view.state.convergence != crate::sync_view::Convergence::Confirmed
                })
        },
    )
    .await;
    h.remote("a").rename(&directory, "B");
    h.remote("a").rename(&directory, "C");
    h.remote("a").move_to(&directory, &h.remote_id("a", "T"));
    gate.release();
    if let Some((gate, request)) = active_demand {
        h.wait_until("ancestor move and upload finish beside held demand", |h| {
            h.local("a").exists("T/C/two.txt") && h.remote_has("a", "T/C/two.txt")
        })
        .await;
        gate.release();
        let path = tokio::time::timeout(std::time::Duration::from_secs(30), request)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(std::fs::read(path).unwrap(), b"demand");
    }
    h.converge_data("a").await;
    h.settle("a").await;
    h.converge("a").await;
    assert!(h.stale_pending("a").is_none());
    assert_eq!(h.remote_id("a", "T/C/one.txt"), original);
    let two = h.remote_id("a", "T/C/two.txt");
    h.local("a")
        .write_atomic("T/C/two.txt", b"atomic replacement");
    h.local("a").write("A/reused.txt", b"different identity");
    h.restart_engine().await;
    h.converge("a").await;
    assert_eq!(h.remote_id("a", "T/C/two.txt"), two);
    assert_ne!(h.remote_id("a", "A"), directory);
    assert_eq!(h.local("a").read("T/C/two.txt"), b"atomic replacement");
    assert_eq!(
        h.remote("a").read(&h.remote_id("a", "A/reused.txt")),
        b"different identity"
    );
    assert!(h.stale_pending("a").is_none());
    h.finish().await;
}

#[tokio::test]
async fn concurrent_ancestor_moves_are_held_before_creating_a_cycle_suite_regular() {
    for workers in [1, 2, 4] {
        let mut h = Scenario::new("ancestor-cycle")
            .concurrency(workers)
            .account("a", Seed::new().remote_dir("A").remote_dir("B"))
            .launch(Mode::Plain)
            .await;
        h.converge("a").await;
        let a = h.remote_id("a", "A");
        let b = h.remote_id("a", "B");
        h.stop_sources("a").await;
        let writes = h.api_mutations("a").len();
        h.local("a").rename("A", "B/A");
        h.remote("a").move_to(&b, &a);
        h.restart_engine().await;
        h.wait_until("both incompatible ancestor moves become conflicts", |h| {
            h.inventory("a")
                .iter()
                .filter(|s| s.prior_conflict.as_ref().is_some_and(|c| !c.resolved))
                .count()
                == 2
        })
        .await;
        assert_held(&h).await;
        assert_eq!(h.api_mutations("a").len(), writes);
        assert_eq!(h.remote_id("a", "A"), a);
        assert_eq!(h.remote_id("a", "A/B"), b);
        assert!(h.local("a").exists("B/A"));
        assert!(!h.local("a").exists("B/A/B"));
        h.finish().await;
    }
}
