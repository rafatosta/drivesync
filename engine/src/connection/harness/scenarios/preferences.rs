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
async fn declining_deletion_preserves_destination_and_restart_requires_fresh_consent_suite_regular()
{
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
    h.restart_engine().await;
    h.refresh("a").await;
    let fresh = proposals(&h, "a", 1).await.remove(0);
    assert_ne!(fresh.id, request.id);
    assert!(!h
        .engine
        .answer_deletions(h.acct("a").account.id.clone(), vec![request.id], true)
        .await
        .unwrap());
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
