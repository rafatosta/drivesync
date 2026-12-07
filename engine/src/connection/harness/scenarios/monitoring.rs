//! Monitoring after convergence: quiet cycles, detection of later changes, debounce and self-induced work.
use super::{super::*, bytes};
use crate::connection::harness::invariants::Work;
use crate::sync_view::ActionKind;
use crate::sync_view::{Convergence, Functional, Operational};
use drive::Mutation;

const QUIET_CYCLES: usize = 4;

#[tokio::test]
async fn configured_scope_propagates_remote_trash_after_restart_suite_regular() {
    super::super::run_isolated_trash_test(
        concat!(
            module_path!(),
            "::configured_scope_propagates_remote_trash_after_restart_suite_regular"
        ),
        async {
            let mut h = Scenario::new("configured-trash")
                .account(
                    "a",
                    Seed::new()
                        .remote_file("remote.txt", b"remote recovery copy")
                        .remote_file("kept.txt", b"kept"),
                )
                .launch(Mode::Policy(crate::SynchronizationPreferences {
                    confirm_deletions: false,
                    ..Default::default()
                }))
                .await;
            h.converge("a").await;
            h.restart_engine().await;
            h.converge("a").await;
            let remote_id = h.remote_id("a", "remote.txt");
            h.remote("a").trash_marked(&remote_id);
            h.converge("a").await;
            assert!(!h.local("a").exists("remote.txt"));
            assert!(h.in_local_trash("a", "remote.txt", b"remote recovery copy"));
            assert_eq!(h.remote("a").read(&remote_id), b"remote recovery copy");
            assert_eq!(h.local("a").read("kept.txt"), b"kept");
            h.finish().await;
        },
    )
    .await;
}

#[tokio::test]
async fn configured_scope_propagates_local_trash_after_restart_suite_regular() {
    super::super::run_isolated_trash_test(
        concat!(
            module_path!(),
            "::configured_scope_propagates_local_trash_after_restart_suite_regular"
        ),
        async {
            let mut h = Scenario::new("configured-local-trash")
                .account(
                    "a",
                    Seed::new()
                        .local_file("local.txt", b"local recovery copy")
                        .remote_file("kept.txt", b"kept"),
                )
                .launch(Mode::Policy(crate::SynchronizationPreferences {
                    confirm_deletions: false,
                    ..Default::default()
                }))
                .await;
            h.converge("a").await;
            let local_id = h.remote_id("a", "local.txt");
            h.restart_engine().await;
            h.converge("a").await;
            h.local("a").trash("local.txt");
            h.converge("a").await;
            assert!(h.remote("a").is_trashed(&local_id));
            assert!(h.in_local_trash("a", "local.txt", b"local recovery copy"));
            assert_eq!(h.remote("a").read(&local_id), b"local recovery copy");
            assert_eq!(h.local("a").read("kept.txt"), b"kept");
            h.finish().await;
        },
    )
    .await;
}

#[tokio::test]
async fn converged_state_stays_quiet_across_monitoring_cycles_suite_regular() {
    let h = Scenario::new("quiet")
        .account(
            "a",
            Seed::new()
                .local_file("l.txt", b"local")
                .remote_file("d/r.txt", b"remote"),
        )
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    let before = Work::capture(&h, "a");
    h.note(format!("observing {QUIET_CYCLES} monitoring cycles"));
    h.observe_cycles("a", QUIET_CYCLES).await;
    h.converge("a").await;
    assert_eq!(
        Work::capture(&h, "a"),
        before,
        "monitoring alone must not create work"
    );
    h.finish().await;
}

#[tokio::test]
async fn converged_state_stays_quiet_across_autonomous_provider_polls_suite_extended() {
    let h = Scenario::new("autonomous-quiet")
        .account("a", Seed::new().remote_file("kept.txt", b"stable"))
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    let id = h.acct("a").account.id.clone();
    let settled = h.engine.account_synchronization_view(&id).unwrap();
    let root = settled
        .root
        .as_ref()
        .expect("running account publishes root");
    assert_eq!(root.state.functional, Functional::Converged);
    assert!(matches!(
        root.state.operational,
        Operational::Idle | Operational::Waiting
    ));
    assert_eq!(root.state.convergence, Convergence::Confirmed);
    assert!(root
        .audit
        .as_ref()
        .is_some_and(|audit| audit.current && audit.complete));
    let before_work = Work::capture(&h, "a");
    let before_inventory = h.inventory("a");
    let before_downloads = h.requests("a", Endpoint::Download);
    h.observe_autonomous_cycles("a", 2).await;
    h.verify("a");
    assert_eq!(Work::capture(&h, "a"), before_work);
    assert_eq!(h.inventory("a"), before_inventory);
    assert_eq!(h.requests("a", Endpoint::Download), before_downloads);
    assert!(h.api_mutations("a").is_empty());
    // A completed provider request can precede publication of the settled observation.
    // Capture the idle sample itself instead of racing the final poll's continuation.
    let mut after = None;
    h.wait_until("the final autonomous poll to settle", |h| {
        let sample = h.engine.account_synchronization_view(&id).unwrap();
        if sample.root.as_ref().is_some_and(|root| {
            matches!(
                root.state.operational,
                Operational::Idle | Operational::Waiting
            )
        }) {
            after = Some(sample);
            true
        } else {
            false
        }
    })
    .await;
    let after = after.unwrap();
    let after_root = after
        .root
        .as_ref()
        .expect("root remains published after polls");
    assert_eq!(after_root.state.functional, Functional::Converged);
    assert!(matches!(
        after_root.state.operational,
        Operational::Idle | Operational::Waiting
    ));
    assert_eq!(after_root.state.convergence, Convergence::Confirmed);
    assert!(after_root
        .audit
        .as_ref()
        .is_some_and(|audit| audit.current && audit.complete));
    h.finish().await;
}

#[tokio::test]
async fn remote_creation_and_modification_are_detected_without_refresh_suite_extended() {
    let h = Scenario::new("autonomous-create-modify")
        .account("a", Seed::new().remote_file("base.txt", b"v1"))
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    let remote = h.remote("a");
    let downloads = h.requests("a", Endpoint::Download);
    let changes = h.requests("a", Endpoint::Changes);
    h.note("remote: create new.txt directly in DriveSim");
    let (new_id, created_marker) =
        remote.create_file_marked(&h.remote_root("a"), "new.txt", b"created remotely");
    h.converge_autonomously("a", changes, created_marker, remote.revision())
        .await;
    assert_eq!(h.local("a").read("new.txt"), b"created remotely");
    assert_eq!(h.remote_id("a", "new.txt"), new_id);
    assert_eq!(h.inventory("a").len(), h.local("a").tree().len());
    assert_eq!(h.requests("a", Endpoint::Download) - downloads, 1);
    let changes = h.requests("a", Endpoint::Changes);
    h.note("remote: modify new.txt directly in DriveSim");
    let modified_marker = remote.modify_marked(&new_id, b"modified remotely");
    h.converge_autonomously("a", changes, modified_marker, remote.revision())
        .await;
    assert_eq!(h.local("a").read("new.txt"), b"modified remotely");
    assert_eq!(h.remote_id("a", "new.txt"), new_id);
    assert_eq!(h.remote("a").read(&new_id), b"modified remotely");
    assert_eq!(h.requests("a", Endpoint::Download) - downloads, 2);
    h.finish().await;
}

#[tokio::test]
async fn changes_request_started_before_remote_edit_does_not_satisfy_autonomous_wait_suite_extended(
) {
    let h = Scenario::new("autonomous-causal-poll")
        .account("a", Seed::new().remote_file("base.txt", b"v1"))
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    let changes = h.requests("a", Endpoint::Changes);
    let gate = Gate::new();
    h.inject("a", Endpoint::Changes, Fault::Hold(gate.clone()), Some(1));
    h.wait_gate(&gate).await;
    assert_eq!(gate.arrivals(), 1);
    assert!(!gate.is_released());
    let id = h.remote_id("a", "base.txt");
    let marker = h.remote("a").modify_marked(&id, b"v2");
    // The one-shot rule has already been consumed; global cleanup must still release the gate.
    h.sim.clear_faults();
    assert!(gate.is_released());
    h.converge_autonomously("a", changes, marker, h.remote("a").revision())
        .await;
    assert_eq!(h.local("a").read("base.txt"), b"v2");
    h.finish().await;
}

#[tokio::test]
async fn remote_rename_and_move_preserve_local_identity_without_content_transfer_suite_extended() {
    let h = Scenario::new("autonomous-rename-move")
        .account(
            "a",
            Seed::new()
                .remote_dir("old")
                .remote_file("old/item.txt", b"payload"),
        )
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    let id = h.remote_id("a", "old/item.txt");
    let inode = h.local("a").inode("old/item.txt");
    let downloads = h.requests("a", Endpoint::Download);
    let remote = h.remote("a");
    let changes = h.requests("a", Endpoint::Changes);
    h.note("remote: rename and move the item directly in DriveSim");
    remote.rename_marked(&id, "renamed.txt");
    let changed_marker = remote.move_to_marked(&id, &h.remote_root("a"));
    h.converge_autonomously("a", changes, changed_marker, remote.revision())
        .await;
    assert!(!h.local("a").exists("old/item.txt"));
    assert_eq!(h.local("a").read("renamed.txt"), b"payload");
    assert_eq!(h.local("a").inode("renamed.txt"), inode);
    assert_eq!(h.remote_id("a", "renamed.txt"), id);
    assert_eq!(h.requests("a", Endpoint::Download), downloads);
    assert_eq!(h.inventory("a").len(), h.local("a").tree().len());
    h.finish().await;
}

#[tokio::test]
async fn remote_change_burst_converges_to_the_explicit_final_state_autonomously_suite_extended() {
    let h = Scenario::new("autonomous-remote-burst")
        .account(
            "a",
            Seed::new()
                .remote_file("hot.txt", b"v0")
                .remote_file("move/item.txt", b"move"),
        )
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    let remote = h.remote("a");
    let hot = h.remote_id("a", "hot.txt");
    let item = h.remote_id("a", "move/item.txt");
    let downloads = h.requests("a", Endpoint::Download);
    let changes = h.requests("a", Endpoint::Changes);
    h.note("remote: burst of successive edits, creation, rename and move");
    remote.modify_marked(&hot, b"v1");
    remote.modify_marked(&hot, b"final");
    remote.create_file_marked(&h.remote_root("a"), "new.txt", b"new");
    remote.rename_marked(&item, "moved.txt");
    let changed_marker = remote.move_to_marked(&item, &h.remote_root("a"));
    h.converge_autonomously("a", changes, changed_marker, remote.revision())
        .await;
    assert_eq!(h.local("a").read("hot.txt"), b"final");
    assert_eq!(h.local("a").read("new.txt"), b"new");
    assert_eq!(h.local("a").read("moved.txt"), b"move");
    assert_eq!(h.remote_id("a", "moved.txt"), item);
    assert_eq!(h.requests("a", Endpoint::Download) - downloads, 2);
    assert_eq!(h.inventory("a").len(), h.local("a").tree().len());
    h.finish().await;
}

#[tokio::test]
async fn remote_trash_is_detected_autonomously_and_keeps_a_recovery_copy_suite_extended() {
    super::super::run_isolated_trash_test(
        concat!(
            module_path!(),
            "::remote_trash_is_detected_autonomously_and_keeps_a_recovery_copy_suite_extended"
        ),
        async {
            let content = bytes(31, 8_000);
            let h = Scenario::new("autonomous-remote-trash")
                .account(
                    "a",
                    Seed::new()
                        .remote_file("gone.bin", &content)
                        .remote_file("kept.txt", b"kept"),
                )
                .launch(Mode::TrashPropagation)
                .await;
            h.converge("a").await;
            let id = h.remote_id("a", "gone.bin");
            let changes = h.requests("a", Endpoint::Changes);
            h.note("remote: move gone.bin to DriveSim trash");
            let changed_marker = h.remote("a").trash_marked(&id);
            h.converge_autonomously("a", changes, changed_marker, h.remote("a").revision())
                .await;
            assert!(!h.local("a").exists("gone.bin"));
            assert!(h.in_local_trash("a", "gone.bin", &content));
            assert!(h.remote("a").is_trashed(&id));
            assert_eq!(h.remote("a").read(&id), content);
            assert_eq!(h.local("a").read("kept.txt"), b"kept");
            h.finish().await;
        },
    )
    .await;
}

#[tokio::test]
async fn remote_change_during_outage_is_found_after_autonomous_recovery_suite_extended() {
    let h = Scenario::new("autonomous-outage-recovery")
        .account("a", Seed::new().remote_file("base.txt", b"base"))
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    let changes = h.requests("a", Endpoint::Changes);
    h.set_unavailable("a", true);
    let remote = h.remote("a");
    let id = h.remote_id("a", "base.txt");
    h.note("remote: modify base.txt while provider requests fail");
    let changed_marker = remote.modify_marked(&id, b"changed during outage");
    h.observe_autonomous_failures("a", 1).await;
    h.set_unavailable("a", false);
    h.converge_autonomously("a", changes, changed_marker, remote.revision())
        .await;
    assert_eq!(h.local("a").read("base.txt"), b"changed during outage");
    assert_eq!(h.remote_id("a", "base.txt"), id);
    assert_eq!(h.remote("a").read(&id), b"changed during outage");
    h.finish().await;
}

#[tokio::test]
async fn simultaneous_accounts_monitor_remotely_and_recover_independently_suite_extended() {
    let h = Scenario::new("autonomous-multi-account")
        .account("a", Seed::new().remote_file("a.txt", b"a0"))
        .account("b", Seed::new().remote_file("b.txt", b"b0"))
        .launch(Mode::Plain)
        .await;
    h.converge_all().await;
    let a_changes = h.requests("a", Endpoint::Changes);
    let b_changes = h.requests("b", Endpoint::Changes);
    let a_id = h.remote_id("a", "a.txt");
    let b_id = h.remote_id("b", "b.txt");
    h.set_unavailable("a", true);
    h.note("remote: edit both account worlds; account a remains unavailable");
    let a_marker = h.remote("a").modify_marked(&a_id, b"a1");
    let b_marker = h.remote("b").modify_marked(&b_id, b"b1");
    h.converge_autonomously("b", b_changes, b_marker, h.remote("b").revision())
        .await;
    assert_eq!(h.local("b").read("b.txt"), b"b1");
    assert_eq!(h.local("a").read("a.txt"), b"a0");
    h.wait_until("account a's provider outage", |h| {
        h.sim
            .log()
            .iter()
            .any(|r| r.subject.as_deref() == Some(&h.acct("a").subject) && r.status >= 500)
    })
    .await;
    h.set_unavailable("a", false);
    h.converge_autonomously("a", a_changes, a_marker, h.remote("a").revision())
        .await;
    assert_eq!(h.local("a").read("a.txt"), b"a1");
    assert_eq!(h.remote_id("a", "a.txt"), a_id);
    assert_eq!(h.remote_id("b", "b.txt"), b_id);
    assert_ne!(h.local("a").root, h.local("b").root);
    assert_eq!(h.inventory("a").len(), h.local("a").tree().len());
    assert_eq!(h.inventory("b").len(), h.local("b").tree().len());
    h.verify("a");
    h.verify("b");
    h.finish().await;
}

#[tokio::test]
async fn a_change_after_convergence_is_detected_and_converges_again_suite_regular() {
    let h = Scenario::new("after-convergence")
        .account("a", Seed::new().remote_file("base.txt", b"base"))
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    h.observe_cycles("a", 2).await;
    let before = h.api_mutations("a").len();
    h.note("local: create late.txt after convergence");
    h.local("a").write("late.txt", b"late");
    h.converge("a").await;
    let created: Vec<_> = h.api_mutations("a").into_iter().skip(before).collect();
    assert_eq!(
        created.len(),
        2,
        "one create and one content write, nothing else: {created:?}"
    );
    assert!(
        matches!(created[0], Mutation::Create { .. })
            && matches!(created[1], Mutation::Content { size: 4, .. })
    );
    let settled = Work::capture(&h, "a");
    h.observe_cycles("a", QUIET_CYCLES).await;
    assert_eq!(
        Work::capture(&h, "a"),
        settled,
        "a further quiet period must stay quiet"
    );
    h.finish().await;
}

#[tokio::test]
async fn downloads_do_not_trigger_uploads_or_further_remote_writes_suite_regular() {
    let h = Scenario::new("no-echo-down")
        .account(
            "a",
            Seed::new()
                .remote_file("one.bin", &bytes(1, 70_000))
                .remote_file("two/three.bin", &bytes(2, 10)),
        )
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    h.observe_cycles("a", QUIET_CYCLES).await;
    assert!(
        h.api_mutations("a").is_empty(),
        "the Engine's own local writes were echoed to the provider"
    );
    assert_eq!(h.completed("a", ActionKind::Upload), 0);
    assert_eq!(
        h.requests("a", Endpoint::UploadStart) + h.requests("a", Endpoint::Create),
        0
    );
    h.finish().await;
}

#[tokio::test]
async fn uploads_do_not_trigger_downloads_or_rewrites_suite_regular() {
    let h = Scenario::new("no-echo-up")
        .account(
            "a",
            Seed::new()
                .local_file("one.bin", &bytes(3, 70_000))
                .local_file("two/three.bin", &bytes(4, 10)),
        )
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    let inodes = Work::capture(&h, "a").local_ids;
    h.observe_cycles("a", QUIET_CYCLES).await;
    assert_eq!(
        h.requests("a", Endpoint::Download),
        0,
        "uploaded content was downloaded again"
    );
    assert_eq!(h.completed("a", ActionKind::Download), 0);
    assert_eq!(
        Work::capture(&h, "a").local_ids,
        inodes,
        "local files were rewritten"
    );
    assert_eq!(
        h.api_mutations("a").len(),
        2 * 2 + 1,
        "two files, one directory: create+content each, create for the directory"
    );
    h.finish().await;
}

#[tokio::test]
async fn bursts_of_local_events_are_debounced_into_few_effects_suite_extended() {
    let h = Scenario::new("local-burst")
        .account("a", Seed::new().local_file("hot.txt", b"v0"))
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    let before = h.api_mutations("a").len();
    h.note("local: 40 rewrites of hot.txt and 25 new files without pause");
    let local = h.local("a");
    for round in 1..=40u8 {
        local.write("hot.txt", &bytes(round, 100 + usize::from(round)));
    }
    for index in 0..25 {
        local.write(
            &format!("burst/file-{index:02}.txt"),
            format!("content {index}").as_bytes(),
        );
    }
    h.converge("a").await;
    let mutations: Vec<_> = h.api_mutations("a").into_iter().skip(before).collect();
    let hot = h.remote_id("a", "hot.txt");
    let hot_writes = mutations
        .iter()
        .filter(|m| matches!(m, Mutation::Content { id, .. } if *id == hot))
        .count();
    let creates = mutations
        .iter()
        .filter(|m| matches!(m, Mutation::Create { .. }))
        .count();
    assert_eq!(
        h.remote("a").read(&hot),
        bytes(40, 140),
        "the final write must win"
    );
    assert!(
        hot_writes <= 3,
        "40 rewrites produced {hot_writes} remote writes; debounce did not coalesce"
    );
    assert_eq!(
        creates, 26,
        "25 files and one directory, each created exactly once: {mutations:?}"
    );
    h.observe_cycles("a", 2).await;
    assert_eq!(
        h.api_mutations("a").len(),
        before + mutations.len(),
        "no work after the burst converged"
    );
    h.finish().await;
}

#[tokio::test]
async fn bursts_of_remote_events_converge_without_duplicate_transfers_suite_extended() {
    let h = Scenario::new("remote-burst")
        .account("a", Seed::new().remote_file("hot.txt", b"v0"))
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    let transfers = h.requests("a", Endpoint::Download);
    let remote = h.remote("a");
    let hot = h.remote_id("a", "hot.txt");
    h.note("remote: 30 modifications of hot.txt and 15 new files");
    for round in 1..=30u8 {
        remote.modify(&hot, &bytes(round, 200 + usize::from(round)));
    }
    for index in 0..15 {
        remote.create_file(
            &h.remote_root("a"),
            &format!("burst-{index:02}.txt"),
            format!("remote {index}").as_bytes(),
        );
    }
    h.converge("a").await;
    assert_eq!(h.local("a").read("hot.txt"), bytes(30, 230));
    let mut expected_files = vec![("hot.txt".to_owned(), bytes(30, 230))];
    expected_files.extend((0..15).map(|index| {
        (
            format!("burst-{index:02}.txt"),
            format!("remote {index}").into_bytes(),
        )
    }));
    let expected_violations =
        super::super::invariants::check_expected_files(&h, "a", &expected_files);
    assert!(expected_violations.is_empty(), "{expected_violations:#?}");
    let downloads = h.requests("a", Endpoint::Download) - transfers;
    assert!(
        downloads <= 15 + 3,
        "{downloads} downloads for 16 changed items"
    );
    h.observe_cycles("a", 2).await;
    assert_eq!(
        h.requests("a", Endpoint::Download) - transfers,
        downloads,
        "no transfers after convergence"
    );
    assert!(h.api_mutations("a").is_empty());
    h.finish().await;
}

#[tokio::test]
async fn an_editor_style_atomic_save_updates_the_same_remote_item_suite_regular() {
    let h = Scenario::new("atomic-save")
        .account("a", Seed::new().local_file("doc.txt", b"v1"))
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    let id = h.remote_id("a", "doc.txt");
    h.note("local: save doc.txt through a temporary file and rename");
    h.local("a").write_atomic("doc.txt", b"v2 saved atomically");
    // Data outcome only: a vanished temporary path can leave a stale pending item (known issue F4).
    h.converge_data("a").await;
    assert_eq!(
        h.remote_id("a", "doc.txt"),
        id,
        "a save must not create a new remote item"
    );
    assert_eq!(h.remote("a").read(&id), b"v2 saved atomically");
    assert!(h.remote("a").trashed().is_empty());
    h.finish().await;
}

#[tokio::test]
async fn appending_to_a_file_is_detected_as_a_modification_suite_regular() {
    let h = Scenario::new("append")
        .account("a", Seed::new().local_file("log.txt", b"line 1\n"))
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    let id = h.remote_id("a", "log.txt");
    h.local("a").append("log.txt", b"line 2\n");
    h.converge("a").await;
    assert_eq!(h.remote("a").read(&id), b"line 1\nline 2\n");
    h.finish().await;
}

#[tokio::test]
async fn initial_and_restarted_source_reads_never_raise_problem_attention_suite_regular() {
    let mut h = Scenario::new("startup-health")
        .account(
            "a",
            Seed::new().remote_file("remote.txt", b"startup evidence"),
        )
        .prepare()
        .await;
    for _ in 0..2 {
        h.inject(
            "a",
            Endpoint::List,
            Fault::Delay(std::time::Duration::from_millis(200)),
            Some(2),
        );
        h.start("a", Mode::Configured).await;
        h.wait_until("complete startup without a problem alert", |h| {
            let Some(view) = h.view("a") else {
                return false;
            };
            assert!(
                view.state.available,
                "reading a source is not an access failure: {:?}",
                view.state
            );
            assert!(
                !view.state.attention.has_problem(),
                "startup must not demand intervention: {:?}",
                view.state
            );
            view.state.convergence == Convergence::Confirmed
        })
        .await;
        h.stop("a").await;
    }
    h.finish().await;
}
