//! Public account policy and deletion-consent regressions.
use super::super::*;
use crate::{
    DeletionRequest, SynchronizationDirection as Direction, SynchronizationPreferences as Policy,
};

async fn proposals(h: &Harness, label: &str, count: usize) -> Vec<DeletionRequest> {
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let entries = h
                .engine
                .pending_deletions(h.acct(label).account.id.clone())
                .await
                .unwrap();
            if entries.len() == count {
                return entries;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("current deletion proposals")
}

#[tokio::test]
async fn configured_deletions_require_exact_account_consent_and_do_not_block_other_files_suite_regular(
) {
    super::super::run_isolated_trash_test(concat!(module_path!(), "::configured_deletions_require_exact_account_consent_and_do_not_block_other_files_suite_regular"), async {
        let h = Scenario::new("deletion-consent")
            .account("a", Seed::new().remote_file("gone.txt", b"recoverable"))
            .account("b", Seed::new().remote_file("kept.txt", b"other account"))
            .launch(Mode::Configured).await;
        h.converge_all().await;
        let id = h.remote_id("a", "gone.txt");
        h.remote("a").trash_marked(&id);
        h.remote("a").create_file(&h.remote_root("a"), "new.txt", b"independent");
        h.refresh("a").await;
        let requests = proposals(&h, "a", 1).await;
        assert!(h.local("a").exists("gone.txt"));
        h.wait_until("independent download while awaiting consent", |h| h.local("a").exists("new.txt")).await;
        let ids = requests.iter().map(|request| request.id.clone()).collect::<Vec<_>>();
        assert!(!h.engine.answer_deletions(h.acct("b").account.id.clone(), ids.clone(), true).await.unwrap());
        assert!(h.engine.answer_deletions(h.acct("a").account.id.clone(), ids.clone(), true).await.unwrap());
        assert!(!h.engine.answer_deletions(h.acct("a").account.id.clone(), ids, true).await.unwrap());
        h.converge("a").await;
        assert!(!h.local("a").exists("gone.txt"));
        assert!(h.in_local_trash("a", "gone.txt", b"recoverable"));
        assert_eq!(h.local("b").read("kept.txt"), b"other account");
        h.finish().await;
    }).await;
}

#[tokio::test]
async fn declining_remote_deletion_restores_provider_copy_and_survives_restart_suite_regular() {
    let mut h = Scenario::new("declined-deletion")
        .account("a", Seed::new().remote_file("gone.txt", b"keep"))
        .launch(Mode::Configured)
        .await;
    h.converge("a").await;
    h.remote("a").trash_marked(&h.remote_id("a", "gone.txt"));
    h.refresh("a").await;
    let request = proposals(&h, "a", 1).await.remove(0);
    assert!(h
        .engine
        .answer_deletions(
            h.acct("a").account.id.clone(),
            vec![request.id.clone()],
            false
        )
        .await
        .unwrap());
    h.observe_cycles("a", 2).await;
    assert!(proposals(&h, "a", 0).await.is_empty());
    assert_eq!(h.local("a").read("gone.txt"), b"keep");
    h.converge("a").await;
    assert!(!h.remote("a").is_trashed(&h.remote_id("a", "gone.txt")));
    h.restart_engine().await;
    h.converge("a").await;
    assert!(h
        .engine
        .pending_deletions(h.acct("a").account.id.clone())
        .await
        .unwrap()
        .is_empty());
    assert_eq!(h.local("a").read("gone.txt"), b"keep");
    h.finish().await;
}

#[tokio::test]
async fn local_trash_waits_for_yes_before_remote_effect_suite_regular() {
    super::super::run_isolated_trash_test(
        concat!(
            module_path!(),
            "::local_trash_waits_for_yes_before_remote_effect_suite_regular"
        ),
        async {
            let h = Scenario::new("local-deletion-consent")
                .account("a", Seed::new().local_file("gone.txt", b"keep"))
                .launch(Mode::Configured)
                .await;
            h.converge("a").await;
            let id = h.remote_id("a", "gone.txt");
            h.local("a").trash("gone.txt");
            h.refresh("a").await;
            let request = proposals(&h, "a", 1).await.remove(0);
            assert!(!h.remote("a").is_trashed(&id));
            assert!(h
                .engine
                .answer_deletions(h.acct("a").account.id.clone(), vec![request.id], true)
                .await
                .unwrap());
            h.converge("a").await;
            assert!(h.remote("a").is_trashed(&id));
            assert_eq!(h.remote("a").read(&id), b"keep");
            h.finish().await;
        },
    )
    .await;
}

#[tokio::test]
async fn one_way_accounts_copy_only_the_selected_source_suite_regular() {
    for direction in [Direction::DownloadOnly, Direction::UploadOnly] {
        let h = Scenario::new("one-way-policy")
            .account(
                "a",
                Seed::new()
                    .local_file("local.txt", b"local")
                    .remote_file("remote.txt", b"remote"),
            )
            .launch(Mode::Policy(Policy {
                direction,
                ..Default::default()
            }))
            .await;
        h.refresh("a").await;
        h.wait_until("selected source copied", |h| match direction {
            Direction::DownloadOnly => h.local("a").exists("remote.txt"),
            Direction::UploadOnly => h.remote_has("a", "local.txt"),
            _ => unreachable!(),
        })
        .await;
        h.observe_cycles("a", 2).await;
        match direction {
            Direction::DownloadOnly => assert!(!h.remote_has("a", "local.txt")),
            Direction::UploadOnly => assert!(!h.local("a").exists("remote.txt")),
            _ => unreachable!(),
        }
        h.wait_until("policy-aware convergence", |h| {
            h.engine
                .account_synchronization_view(&h.acct("a").account.id)
                .and_then(|view| view.root.clone())
                .is_some_and(|root| {
                    root.state.convergence == crate::sync_view::Convergence::Confirmed
                })
        })
        .await;
        h.finish().await;
    }
}

#[tokio::test]
async fn disabled_deletion_propagation_preserves_destination_without_consent_prompts_suite_regular()
{
    let h = Scenario::new("deletions-disabled")
        .account("a", Seed::new().remote_file("gone.txt", b"keep"))
        .launch(Mode::Policy(Policy {
            propagate_deletions: false,
            ..Default::default()
        }))
        .await;
    h.converge("a").await;
    h.remote("a").trash_marked(&h.remote_id("a", "gone.txt"));
    h.refresh("a").await;
    h.observe_cycles("a", 2).await;
    assert_eq!(h.local("a").read("gone.txt"), b"keep");
    assert!(proposals(&h, "a", 0).await.is_empty());
    h.finish().await;
}

#[tokio::test]
async fn batch_consent_never_approves_an_undisplayed_deletion_suite_regular() {
    super::super::run_isolated_trash_test(
        concat!(
            module_path!(),
            "::batch_consent_never_approves_an_undisplayed_deletion_suite_regular"
        ),
        async {
            let h = Scenario::new("batch-deletion-consent")
                .account(
                    "a",
                    Seed::new()
                        .remote_file("one.txt", b"one")
                        .remote_file("two.txt", b"two")
                        .remote_file("three.txt", b"three"),
                )
                .launch(Mode::Configured)
                .await;
            h.converge("a").await;
            for name in ["one.txt", "two.txt", "three.txt"] {
                h.remote("a").trash_marked(&h.remote_id("a", name));
            }
            h.refresh("a").await;
            let requests = proposals(&h, "a", 3).await;
            let displayed = &requests[..2];
            let ids = displayed.iter().map(|request| request.id.clone()).collect();
            assert!(h
                .engine
                .answer_deletions(h.acct("a").account.id.clone(), ids, true)
                .await
                .unwrap());
            h.wait_until("only displayed deletions applied", |h| {
                displayed
                    .iter()
                    .all(|request| !h.local("a").exists(request.path.to_str().unwrap()))
            })
            .await;
            assert!(h.local("a").exists(requests[2].path.to_str().unwrap()));
            let remaining = proposals(&h, "a", 1).await;
            assert_eq!(remaining[0].id, requests[2].id);
            assert!(h
                .engine
                .answer_deletions(
                    h.acct("a").account.id.clone(),
                    vec![remaining[0].id.clone()],
                    false
                )
                .await
                .unwrap());
            h.finish().await;
        },
    )
    .await;
}

#[tokio::test]
async fn confirmed_scope_exit_still_requires_yes_and_respects_download_only_suite_regular() {
    for direction in [Direction::Bidirectional, Direction::DownloadOnly] {
        let h = Scenario::new("scope-exit-policy")
            .account("a", Seed::new().local_file("file.txt", b"outside copy"))
            .launch(Mode::Configured)
            .await;
        h.converge("a").await;
        if direction == Direction::DownloadOnly {
            h.engine
                .configure_synchronization_with_preferences(
                    h.acct("a").request(),
                    Policy {
                        direction,
                        ..Default::default()
                    },
                )
                .await
                .unwrap();
        }
        let id = h.remote_id("a", "file.txt");
        let outside = h.directory.join("outside.txt");
        std::fs::rename(h.local("a").path("file.txt"), &outside).unwrap();
        h.refresh("a").await;
        if direction == Direction::DownloadOnly {
            h.observe_cycles("a", 2).await;
            assert!(proposals(&h, "a", 0).await.is_empty());
            assert!(!h.remote("a").is_trashed(&id));
            assert_eq!(std::fs::read(&outside).unwrap(), b"outside copy");
            h.finish().await;
            continue;
        }
        let request = proposals(&h, "a", 1).await.remove(0);
        assert!(!h.remote("a").is_trashed(&id));
        assert!(h
            .engine
            .answer_deletions(h.acct("a").account.id.clone(), vec![request.id], true)
            .await
            .unwrap());
        h.converge("a").await;
        assert!(h.remote("a").is_trashed(&id));
        assert_eq!(std::fs::read(outside).unwrap(), b"outside copy");
        h.finish().await;
    }
}

#[tokio::test]
async fn declining_local_tree_deletion_restores_ancestors_and_files_suite_regular() {
    let h = Scenario::new("refuse-local-tree")
        .with_timeout(std::time::Duration::from_secs(20))
        .account(
            "a",
            Seed::new()
                .remote_file("parent/nested/file.txt", b"restore me")
                .remote_file("kept.txt", b"independent"),
        )
        .launch(Mode::Configured)
        .await;
    h.converge("a").await;
    let outside = h.directory.join("outside-parent");
    std::fs::rename(h.local("a").path("parent"), &outside).unwrap();
    h.refresh("a").await;
    let pending = proposals(&h, "a", 1).await;
    assert!(h
        .engine
        .answer_deletions(
            h.acct("a").account.id.clone(),
            pending.into_iter().map(|e| e.id).collect(),
            false
        )
        .await
        .unwrap());
    h.converge("a").await;
    assert_eq!(h.local("a").read("parent/nested/file.txt"), b"restore me");
    assert_eq!(
        std::fs::read(outside.join("nested/file.txt")).unwrap(),
        b"restore me"
    );
    assert!(h
        .engine
        .pending_deletions(h.acct("a").account.id.clone())
        .await
        .unwrap()
        .is_empty());
    assert!(h
        .api_mutations("a")
        .iter()
        .all(|m| !matches!(m, drive::Mutation::Trash { .. })));
    h.finish().await;
}

#[tokio::test]
async fn declining_remote_tree_deletion_restores_parent_and_explicitly_trashed_child_suite_regular()
{
    let h = Scenario::new("refuse-remote-tree")
        .with_timeout(std::time::Duration::from_secs(20))
        .account(
            "a",
            Seed::new().remote_file("tree/nested/file.txt", b"retained local"),
        )
        .launch(Mode::Configured)
        .await;
    h.converge("a").await;
    let id = h.remote_id("a", "tree/nested/file.txt");
    let parent = h.remote_id("a", "tree");
    h.remote("a").trash_marked(&id);
    h.remote("a").trash_marked(&parent);
    h.refresh("a").await;
    let pending = proposals(&h, "a", 1).await;
    assert!(h
        .engine
        .answer_deletions(
            h.acct("a").account.id.clone(),
            pending.into_iter().map(|e| e.id).collect(),
            false
        )
        .await
        .unwrap());
    h.converge("a").await;
    assert!(!h.remote("a").is_trashed(&id));
    assert!(!h.remote("a").is_trashed(&parent));
    assert_eq!(h.local("a").read("tree/nested/file.txt"), b"retained local");
    h.finish().await;
}

#[tokio::test]
async fn declining_on_demand_tree_deletion_recreates_placeholders_without_downloading_suite_regular(
) {
    let h = Scenario::new("refuse-placeholders")
        .with_timeout(std::time::Duration::from_secs(20))
        .account(
            "a",
            Seed::new().remote_file("tree/file.bin", b"remote content"),
        )
        .launch(Mode::OnDemand)
        .await;
    h.converge("a").await;
    let mut request = h.acct("a").request();
    request.on_demand = true;
    h.engine.configure_synchronization(request).await.unwrap();
    h.converge("a").await;
    let downloads = h.requests("a", Endpoint::Download);
    let outside = h.directory.join("outside-placeholders");
    std::fs::rename(h.local("a").path("tree"), &outside).unwrap();
    h.refresh("a").await;
    let pending = proposals(&h, "a", 1).await;
    assert!(h
        .engine
        .answer_deletions(
            h.acct("a").account.id.clone(),
            pending.into_iter().map(|e| e.id).collect(),
            false
        )
        .await
        .unwrap());
    h.converge("a").await;
    assert!(h.local("a").exists("tree/file.bin.dsync"));
    assert_eq!(h.requests("a", Endpoint::Download), downloads);
    h.finish().await;
}

#[tokio::test]
async fn declining_deletion_is_explicit_undo_even_with_one_way_sync_suite_regular() {
    for direction in [Direction::DownloadOnly, Direction::UploadOnly] {
        let h = Scenario::new("refuse-one-way")
            .with_timeout(std::time::Duration::from_secs(20))
            .account("a", Seed::new().local_file("file.txt", b"restore both"))
            .launch(Mode::Configured)
            .await;
        h.converge("a").await;
        h.engine
            .configure_synchronization_with_preferences(
                h.acct("a").request(),
                Policy {
                    direction,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let id = h.remote_id("a", "file.txt");
        if direction == Direction::DownloadOnly {
            h.remote("a").trash_marked(&id);
        } else {
            std::fs::rename(
                h.local("a").path("file.txt"),
                h.directory.join("outside.txt"),
            )
            .unwrap();
        }
        h.refresh("a").await;
        let pending = proposals(&h, "a", 1).await;
        assert!(h
            .engine
            .answer_deletions(
                h.acct("a").account.id.clone(),
                pending.into_iter().map(|e| e.id).collect(),
                false
            )
            .await
            .unwrap());
        h.converge("a").await;
        assert!(!h.remote("a").is_trashed(&id));
        assert_eq!(h.local("a").read("file.txt"), b"restore both");
        h.finish().await;
    }
}

#[tokio::test]
async fn declining_deletion_recovers_lost_untrash_response_without_replaying_effect_suite_extended()
{
    let h = Scenario::new("refuse-lost-receipt")
        .with_timeout(std::time::Duration::from_secs(20))
        .account("a", Seed::new().remote_file("file.txt", b"retained"))
        .launch(Mode::Configured)
        .await;
    h.converge("a").await;
    let id = h.remote_id("a", "file.txt");
    h.remote("a").trash_marked(&id);
    h.refresh("a").await;
    let pending = proposals(&h, "a", 1).await;
    let before = h.requests("a", Endpoint::Update);
    h.inject_for("a", Endpoint::Update, &id, Fault::DropAfterApply, Some(1));
    assert!(h
        .engine
        .answer_deletions(
            h.acct("a").account.id.clone(),
            pending.into_iter().map(|e| e.id).collect(),
            false
        )
        .await
        .unwrap());
    h.converge("a").await;
    assert!(!h.remote("a").is_trashed(&id));
    assert_eq!(h.requests("a", Endpoint::Update) - before, 1);
    assert_eq!(h.local("a").read("file.txt"), b"retained");
    h.finish().await;
}
