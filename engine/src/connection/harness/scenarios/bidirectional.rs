//! Bidirectional propagation of independent changes after an established baseline.
use super::{super::*, bytes};

async fn established(seed: Seed, mode: Mode) -> Harness {
    let h = Scenario::new("bidirectional")
        .account("a", seed)
        .launch(mode)
        .await;
    h.converge("a").await;
    h
}

#[tokio::test]
async fn local_creation_reaches_the_remote_suite_regular() {
    let h = established(Seed::new().remote_file("base.txt", b"base"), Mode::Plain).await;
    h.note("local: create dir/new.txt");
    h.local("a").write("dir/new.txt", b"created locally");
    h.converge("a").await;
    assert_eq!(
        h.remote("a").read(&h.remote_id("a", "dir/new.txt")),
        b"created locally"
    );
    h.finish().await;
}

#[tokio::test]
async fn remote_creation_reaches_the_local_tree_suite_regular() {
    let h = established(Seed::new().local_file("base.txt", b"base"), Mode::Plain).await;
    h.note("remote: create dir/new.txt");
    let dir = h.remote("a").create_folder(&h.remote_root("a"), "dir");
    h.remote("a")
        .create_file(&dir, "new.txt", b"created remotely");
    h.converge("a").await;
    assert_eq!(h.local("a").read("dir/new.txt"), b"created remotely");
    h.finish().await;
}

#[tokio::test]
async fn local_modification_reaches_the_remote_as_the_same_item_suite_regular() {
    let h = established(Seed::new().local_file("doc.txt", b"v1"), Mode::Plain).await;
    let id = h.remote_id("a", "doc.txt");
    let new = bytes(7, 300_000);
    h.note("local: rewrite doc.txt (300000 bytes)");
    h.local("a").write("doc.txt", &new);
    h.converge("a").await;
    assert_eq!(
        h.remote_id("a", "doc.txt"),
        id,
        "an update must keep the remote identity"
    );
    assert_eq!(h.remote("a").read(&id), new);
    h.finish().await;
}

#[tokio::test]
async fn remote_modification_reaches_the_local_file_in_place_suite_regular() {
    let h = established(Seed::new().remote_file("doc.txt", b"v1"), Mode::Plain).await;
    let id = h.remote_id("a", "doc.txt");
    h.note("remote: modify doc.txt");
    h.remote("a").modify(&id, b"version two, longer");
    h.converge("a").await;
    assert_eq!(h.local("a").read("doc.txt"), b"version two, longer");
    let expected_violations = super::super::invariants::check_expected_files(
        &h,
        "a",
        &[("doc.txt".into(), b"version two, longer".to_vec())],
    );
    assert!(expected_violations.is_empty(), "{expected_violations:#?}");
    h.finish().await;
}

#[tokio::test]
async fn local_rename_preserves_remote_identity_suite_regular() {
    let h = established(Seed::new().local_file("old.txt", b"content"), Mode::Plain).await;
    let id = h.remote_id("a", "old.txt");
    h.note("local: rename old.txt -> new.txt");
    h.local("a").rename("old.txt", "new.txt");
    h.converge("a").await;
    assert_eq!(h.remote_id("a", "new.txt"), id);
    assert!(!h.remote_has("a", "old.txt"));
    assert!(
        h.remote("a").trashed().is_empty(),
        "a rename must not trash anything"
    );
    h.finish().await;
}

#[tokio::test]
async fn remote_rename_preserves_local_identity_suite_regular() {
    let h = established(Seed::new().remote_file("old.txt", b"content"), Mode::Plain).await;
    let inode = h.local("a").inode("old.txt");
    h.note("remote: rename old.txt -> new.txt");
    h.remote("a")
        .rename(&h.remote_id("a", "old.txt"), "new.txt");
    h.converge("a").await;
    assert!(!h.local("a").exists("old.txt"));
    assert_eq!(
        h.local("a").inode("new.txt"),
        inode,
        "a rename must not rewrite the file"
    );
    h.finish().await;
}

#[tokio::test]
async fn local_move_preserves_remote_identity_suite_regular() {
    let h = established(
        Seed::new()
            .local_file("a/file.txt", b"content")
            .local_dir("b"),
        Mode::Plain,
    )
    .await;
    let id = h.remote_id("a", "a/file.txt");
    h.note("local: move a/file.txt -> b/file.txt");
    h.local("a").rename("a/file.txt", "b/file.txt");
    h.converge("a").await;
    assert_eq!(h.remote_id("a", "b/file.txt"), id);
    assert_eq!(h.remote("a").parent(&id), Some(h.remote_id("a", "b")));
    h.finish().await;
}

#[tokio::test]
async fn remote_move_preserves_local_identity_suite_regular() {
    let h = established(
        Seed::new()
            .remote_file("a/file.txt", b"content")
            .remote_dir("b"),
        Mode::Plain,
    )
    .await;
    let inode = h.local("a").inode("a/file.txt");
    h.note("remote: move a/file.txt -> b/file.txt");
    h.remote("a")
        .move_to(&h.remote_id("a", "a/file.txt"), &h.remote_id("a", "b"));
    h.converge("a").await;
    assert_eq!(h.local("a").inode("b/file.txt"), inode);
    assert!(!h.local("a").exists("a/file.txt"));
    h.finish().await;
}

#[tokio::test]
async fn local_deletion_trashes_the_remote_item_recoverably_suite_regular() {
    super::super::run_isolated_trash_test(
        concat!(
            module_path!(),
            "::local_deletion_trashes_the_remote_item_recoverably_suite_regular"
        ),
        async {
            let content = bytes(11, 5000);
            let h = established(
                Seed::new()
                    .local_file("gone.bin", &content)
                    .local_file("kept.txt", b"kept"),
                Mode::TrashPropagation,
            )
            .await;
            let id = h.remote_id("a", "gone.bin");
            h.note("local: move gone.bin to the desktop trash");
            h.local("a").trash("gone.bin");
            h.converge("a").await;
            assert!(
                h.remote("a").is_trashed(&id),
                "deletion must be a recoverable trash"
            );
            assert_eq!(
                h.remote("a").read(&id),
                content,
                "trashed content is retained"
            );
            assert!(h.remote_has("a", "kept.txt"));
            h.finish().await;
        },
    )
    .await;
}

#[tokio::test]
async fn permanent_local_removal_propagates_only_to_provider_trash_suite_regular() {
    let content = bytes(13, 3000);
    let h = established(
        Seed::new().local_file("gone.bin", &content),
        Mode::TrashPropagation,
    )
    .await;
    let id = h.remote_id("a", "gone.bin");
    h.note("external action: remove gone.bin without desktop trash");
    h.local("a").remove("gone.bin");
    h.converge("a").await;
    assert!(h.remote("a").is_trashed(&id));
    assert_eq!(h.remote("a").read(&id), content);
    h.finish().await;
}

#[tokio::test]
async fn moving_a_local_tree_out_propagates_confirmed_scope_absence_suite_regular() {
    let h = Scenario::new("local-tree-exit")
        .with_timeout(std::time::Duration::from_secs(20))
        .account(
            "a",
            Seed::new()
                .local_file("tree/nested/gone.bin", b"retained outside")
                .local_file("kept.txt", b"kept"),
        )
        .launch(Mode::TrashPropagation)
        .await;
    h.converge("a").await;
    let file = h.remote_id("a", "tree/nested/gone.bin");
    let tree = h.remote_id("a", "tree");
    let outside = h.directory.join("outside-local-tree");
    std::fs::rename(h.local("a").path("tree"), &outside).unwrap();
    h.converge("a").await;
    assert!(h.remote("a").is_trashed(&file));
    assert!(h.remote("a").is_trashed(&tree));
    assert_eq!(
        std::fs::read(outside.join("nested/gone.bin")).unwrap(),
        b"retained outside"
    );
    assert_eq!(h.local("a").read("kept.txt"), b"kept");
    h.finish().await;
}

#[tokio::test]
async fn remote_trash_moves_the_local_file_to_recoverable_trash_suite_regular() {
    super::super::run_isolated_trash_test(
        concat!(
            module_path!(),
            "::remote_trash_moves_the_local_file_to_recoverable_trash_suite_regular"
        ),
        async {
            let content = bytes(12, 4000);
            let h = established(
                Seed::new()
                    .remote_file("gone.bin", &content)
                    .remote_file("kept.txt", b"kept"),
                Mode::TrashPropagation,
            )
            .await;
            h.note("remote: trash gone.bin");
            h.remote("a").trash(&h.remote_id("a", "gone.bin"));
            h.converge("a").await;
            assert!(!h.local("a").exists("gone.bin"));
            assert!(
                h.in_local_trash("a", "gone.bin", &content),
                "the local copy must be recoverable"
            );
            assert_eq!(h.local("a").read("kept.txt"), b"kept");
            h.finish().await;
        },
    )
    .await;
}

#[tokio::test]
async fn trashing_an_empty_directory_propagates_suite_regular() {
    super::super::run_isolated_trash_test(
        concat!(
            module_path!(),
            "::trashing_an_empty_directory_propagates_suite_regular"
        ),
        async {
            let h = established(
                Seed::new().local_dir("empty").local_file("kept.txt", b"k"),
                Mode::TrashPropagation,
            )
            .await;
            let id = h.remote_id("a", "empty");
            h.note("local: trash the empty directory");
            h.local("a").trash("empty");
            h.converge("a").await;
            assert!(h.remote("a").is_trashed(&id));
            h.finish().await;
        },
    )
    .await;
}

/// Current behavior: a directory trashed with its content, as file managers do, cannot be
/// verified because the children's parents vanish too. The Engine must hold back without loss.
#[tokio::test]
async fn trashing_a_whole_directory_at_once_is_held_back_without_loss_suite_regular() {
    super::super::run_isolated_trash_test(
        concat!(
            module_path!(),
            "::trashing_a_whole_directory_at_once_is_held_back_without_loss_suite_regular"
        ),
        async {
            let h = established(
                Seed::new()
                    .local_file("d/x.txt", b"x")
                    .local_file("d/e/y.txt", b"y"),
                Mode::TrashPropagation,
            )
            .await;
            h.note("local: trash directory d with its content in one move");
            h.local("a").trash("d");
            h.wait_until("the Engine surfaces the held-back deletion", |h| {
                h.view_pending("a") > 0
            })
            .await;
            assert_eq!(
                h.remote("a").tree(&h.remote_root("a")).len(),
                4,
                "nothing may be trashed remotely"
            );
            assert!(h.remote("a").trashed().is_empty());
            assert!(
                !h.converged("a"),
                "an unresolved deletion must not be reported as convergence"
            );
            h.finish().await;
        },
    )
    .await;
}

#[tokio::test]
async fn simultaneous_changes_to_independent_files_all_propagate_suite_regular() {
    super::super::run_isolated_trash_test(
        concat!(
            module_path!(),
            "::simultaneous_changes_to_independent_files_all_propagate_suite_regular"
        ),
        async {
            let h = established(
                Seed::new()
                    .local_file("l-edit.txt", b"l0")
                    .local_file("r-edit.txt", b"r0")
                    .local_file("l-rename.txt", b"lr")
                    .local_file("r-rename.txt", b"rr")
                    .local_file("l-delete.txt", b"ld")
                    .local_file("r-delete.txt", b"rd"),
                Mode::TrashPropagation,
            )
            .await;
            let remote = h.remote("a");
            h.note(
                "concurrently: local edit/rename/delete/create and remote edit/rename/trash/create",
            );
            h.local("a").write("l-edit.txt", b"l1 edited");
            h.local("a").rename("l-rename.txt", "l-renamed.txt");
            h.local("a").trash("l-delete.txt");
            h.local("a").write("l-new.txt", b"new local");
            remote.modify(&h.remote_id("a", "r-edit.txt"), b"r1 edited");
            remote.rename(&h.remote_id("a", "r-rename.txt"), "r-renamed.txt");
            remote.trash(&h.remote_id("a", "r-delete.txt"));
            remote.create_file(&h.remote_root("a"), "r-new.txt", b"new remote");
            h.converge("a").await;
            for (path, content) in [
                ("l-edit.txt", &b"l1 edited"[..]),
                ("r-edit.txt", b"r1 edited"),
                ("l-new.txt", b"new local"),
                ("r-new.txt", b"new remote"),
            ] {
                assert_eq!(h.local("a").read(path), content, "{path}");
            }
            assert!(h.local("a").exists("l-renamed.txt") && h.local("a").exists("r-renamed.txt"));
            assert!(!h.local("a").exists("l-delete.txt") && !h.local("a").exists("r-delete.txt"));
            h.finish().await;
        },
    )
    .await;
}

#[tokio::test]
async fn local_internal_moves_and_renames_never_become_deletions_suite_regular() {
    let h = established(
        Seed::new()
            .local_file("a/file.txt", b"same incarnation")
            .local_dir("b"),
        Mode::TrashPropagation,
    )
    .await;
    let id = h.remote_id("a", "a/file.txt");
    h.local("a").rename("a/file.txt", "b/renamed.txt");
    h.converge("a").await;
    assert_eq!(h.remote_id("a", "b/renamed.txt"), id);
    h.local("a").rename("b", "relocated");
    h.converge("a").await;
    assert_eq!(h.remote_id("a", "relocated/renamed.txt"), id);
    assert!(h
        .api_mutations("a")
        .iter()
        .all(|mutation| !matches!(mutation, drive::Mutation::Trash { .. })));
    h.finish().await;
}

#[tokio::test]
async fn unavailable_local_root_suspends_deletions_until_access_recovers_suite_regular() {
    let h = established(
        Seed::new().local_file("file.txt", b"must survive"),
        Mode::TrashPropagation,
    )
    .await;
    let id = h.remote_id("a", "file.txt");
    let mutations = h.api_mutations("a").len();
    let detached = h.directory.join("detached-root");
    std::fs::rename(&h.local("a").root, &detached).unwrap();
    h.refresh("a").await;
    h.wait_until("unavailable root suspended", |h| {
        h.view("a").is_some_and(|view| !view.state.available)
    })
    .await;
    assert_eq!(h.api_mutations("a").len(), mutations);
    assert!(!h.remote("a").is_trashed(&id));
    std::fs::rename(&detached, &h.local("a").root).unwrap();
    h.converge("a").await;
    assert_eq!(h.local("a").read("file.txt"), b"must survive");
    h.finish().await;
}

#[tokio::test]
async fn local_scope_exit_with_remote_edits_is_a_conflict_not_deletion_suite_regular() {
    let mut h = established(
        Seed::new().local_file("file.txt", b"baseline"),
        Mode::TrashPropagation,
    )
    .await;
    let id = h.remote_id("a", "file.txt");
    h.stop("a").await;
    std::fs::rename(
        h.local("a").path("file.txt"),
        h.directory.join("outside.txt"),
    )
    .unwrap();
    h.remote("a").modify(&id, b"remote edit must survive");
    h.start("a", Mode::TrashPropagation).await;
    h.refresh("a").await;
    h.wait_until("remote edit conflicts with local absence", |h| {
        h.blocker("a") == Some(crate::SynchronizationIssueKind::Conflict)
    })
    .await;
    assert!(!h.remote("a").is_trashed(&id));
    assert_eq!(h.remote("a").read(&id), b"remote edit must survive");
    assert!(h
        .api_mutations("a")
        .iter()
        .all(|mutation| !matches!(mutation, drive::Mutation::Trash { .. })));
    h.finish().await;
}

#[tokio::test]
async fn moved_out_tree_recovers_lost_trash_response_without_replaying_effects_suite_extended() {
    let h = established(
        Seed::new().local_file("tree/file.txt", b"retained outside"),
        Mode::TrashPropagation,
    )
    .await;
    let id = h.remote_id("a", "tree/file.txt");
    h.inject_for("a", Endpoint::Update, &id, Fault::DropAfterApply, Some(1));
    let outside = h.directory.join("outside-tree");
    std::fs::rename(h.local("a").path("tree"), &outside).unwrap();
    h.converge("a").await;
    assert!(h.remote("a").is_trashed(&id));
    assert_eq!(h.api_mutations("a").iter().filter(|mutation| matches!(mutation, drive::Mutation::Trash { id: affected } if affected == &id)).count(), 1);
    assert_eq!(
        std::fs::read(outside.join("file.txt")).unwrap(),
        b"retained outside"
    );
    h.finish().await;
}
