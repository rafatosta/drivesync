//! Monitoring after convergence: quiet cycles, detection of later changes, debounce and self-induced work.
use super::{super::*, bytes};
use crate::connection::harness::invariants::Work;
use crate::sync_view::ActionKind;
use drive::Mutation;

const QUIET_CYCLES: usize = 4;

#[tokio::test]
async fn converged_state_stays_quiet_across_monitoring_cycles() {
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
async fn a_change_after_convergence_is_detected_and_converges_again() {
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
async fn downloads_do_not_trigger_uploads_or_further_remote_writes() {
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
async fn uploads_do_not_trigger_downloads_or_rewrites() {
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
async fn bursts_of_local_events_are_debounced_into_few_effects() {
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
async fn bursts_of_remote_events_converge_without_duplicate_transfers() {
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
async fn an_editor_style_atomic_save_updates_the_same_remote_item() {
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
async fn appending_to_a_file_is_detected_as_a_modification() {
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
