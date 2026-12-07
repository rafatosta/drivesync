//! Real Engine demand policies and transitions, with no GUI or desktop dependency.
use super::super::*;
use crate::{models::ContentAvailability, placeholder::Placeholder, sync_view::ItemState};

#[tokio::test]
async fn on_demand_initial_sync_is_remote_only_without_media_requests_suite_regular() {
    let h = Scenario::new("on-demand-initial")
        .account(
            "a",
            Seed::new()
                .remote_file("d/report.pdf", b"remote content")
                .local_file("existing.txt", b"local"),
        )
        .launch(Mode::OnDemand)
        .await;
    h.converge("a").await;
    let descriptor = Placeholder::decode(&h.local("a").read("d/report.pdf.dsync")).unwrap();
    assert_eq!(
        descriptor.identity().remote_id.0,
        h.remote_id("a", "d/report.pdf")
    );
    assert!(!h.local("a").exists("d/report.pdf"));
    assert!(h
        .sim
        .log()
        .iter()
        .all(|entry| entry.endpoint != Endpoint::Download));
    let catalog = h
        .engine
        .item_synchronization_states(h.acct("a").account.id.clone())
        .await
        .unwrap()
        .unwrap();
    let item = catalog
        .items
        .iter()
        .find(|item| item.identity.item_id.as_ref() == Some(&descriptor.identity().item_id))
        .unwrap();
    assert_eq!(item.availability, ContentAvailability::RemoteOnly);
    assert_eq!(item.state, ItemState::Synchronized);
    h.finish().await;
}

#[tokio::test]
async fn on_demand_materialization_coalesces_and_then_syncs_conventionally_suite_regular() {
    let h = Scenario::new("on-demand-materialize")
        .account(
            "a",
            Seed::new().remote_file("report.pdf", b"remote content"),
        )
        .launch(Mode::OnDemand)
        .await;
    h.converge("a").await;
    let descriptor = Placeholder::decode(&h.local("a").read("report.pdf.dsync")).unwrap();
    let account = h.acct("a").account.id.clone();
    let item = descriptor.identity().item_id.clone();
    let (first, second) = tokio::time::timeout(std::time::Duration::from_secs(30), async {
        tokio::join!(
            h.engine.materialize(account.clone(), item.clone()),
            h.engine.materialize(account.clone(), item.clone())
        )
    })
    .await
    .unwrap_or_else(|_| h.fail("materialization requests did not complete"));
    assert_eq!(first.unwrap(), h.local("a").path("report.pdf"));
    assert_eq!(second.unwrap(), h.local("a").path("report.pdf"));
    h.converge("a").await;
    assert!(!h.local("a").exists("report.pdf.dsync"));
    assert_eq!(h.local("a").read("report.pdf"), b"remote content");
    let id = h.remote_id("a", "report.pdf");
    h.local("a").write("report.pdf", b"local edit");
    h.converge("a").await;
    assert_eq!(h.remote("a").read(&id), b"local edit");
    h.remote("a").modify(&id, b"remote edit");
    h.converge("a").await;
    assert_eq!(h.local("a").read("report.pdf"), b"remote edit");
    h.finish().await;
}

#[tokio::test]
async fn on_demand_policy_changes_preserve_local_content_and_materialize_remaining_items_suite_regular(
) {
    let h = Scenario::new("on-demand-policy")
        .account("a", Seed::new().remote_file("first.txt", b"first"))
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    let account = h.acct("a").account.id.clone();
    let session = h
        .engine
        .account_synchronization_view(&account)
        .unwrap()
        .root
        .as_ref()
        .unwrap()
        .session;
    h.engine.set_on_demand(account.clone(), true).await.unwrap();
    h.remote("a")
        .create_file(&h.remote_root("a"), "second.txt", b"second");
    h.converge("a").await;
    assert_eq!(h.local("a").read("first.txt"), b"first");
    assert!(h.local("a").exists("second.txt.dsync"));
    h.engine
        .set_on_demand(account.clone(), false)
        .await
        .unwrap();
    h.wait_until(
        "the remaining placeholder is automatically materialized",
        |h| h.local("a").exists("second.txt"),
    )
    .await;
    h.converge("a").await;
    assert_eq!(h.local("a").read("second.txt"), b"second");
    assert!(!h.local("a").exists("second.txt.dsync"));
    assert_eq!(
        h.engine
            .account_synchronization_view(&account)
            .unwrap()
            .root
            .as_ref()
            .unwrap()
            .session,
        session
    );
    h.finish().await;
}

#[tokio::test]
async fn on_demand_weak_metadata_and_remote_changes_never_fetch_deferred_content_suite_regular() {
    let mut h = Scenario::new("on-demand-weak-metadata")
        .account("a", Seed::new().remote_file("source.txt", b"first"))
        .prepare()
        .await;
    let id = h.remote_id("a", "source.txt");
    h.remote("a").omit_sha256(&id);
    h.start("a", Mode::OnDemand).await;
    h.converge("a").await;
    h.remote("a").modify(&id, b"changed remote content");
    h.remote("a").rename(&id, "renamed.txt");
    h.converge("a").await;
    let descriptor = Placeholder::decode(&h.local("a").read("renamed.txt.dsync")).unwrap();
    assert_eq!(descriptor.identity().remote_id.0, id);
    assert_eq!(h.requests("a", Endpoint::Download), 0);
    assert!(h.api_mutations("a").is_empty());
    h.finish().await;
}

#[tokio::test]
async fn on_demand_copies_and_destination_collisions_preserve_user_data_suite_regular() {
    let h = Scenario::new("on-demand-copy-collision")
        .account("a", Seed::new().remote_file("source.txt", b"remote"))
        .launch(Mode::OnDemand)
        .await;
    h.converge("a").await;
    let bytes = h.local("a").read("source.txt.dsync");
    h.local("a").write("copy.dsync", &bytes);
    h.local("a").write("source.txt", b"user destination");
    h.settle("a").await;
    let descriptor = Placeholder::decode(&bytes).unwrap();
    assert!(h
        .engine
        .materialize(
            h.acct("a").account.id.clone(),
            descriptor.identity().item_id.clone()
        )
        .await
        .is_err());
    assert_eq!(h.local("a").read("source.txt"), b"user destination");
    assert_eq!(h.local("a").read("source.txt.dsync"), bytes);
    assert_eq!(
        h.remote("a").read(&descriptor.identity().remote_id.0),
        b"remote"
    );
    assert_eq!(h.remote("a").children(&h.remote_root("a")).len(), 1);
    assert!(h.api_mutations("a").is_empty());
    h.finish().await;
}

#[tokio::test]
async fn on_demand_local_location_edits_preserve_remote_identity_without_upload_suite_regular() {
    let h = Scenario::new("on-demand-location")
        .account(
            "a",
            Seed::new()
                .remote_file("source.txt", b"remote")
                .remote_dir("folder"),
        )
        .launch(Mode::OnDemand)
        .await;
    h.converge("a").await;
    let id = h.remote_id("a", "source.txt");
    h.local("a").rename("source.txt.dsync", "renamed.txt.dsync");
    h.converge("a").await;
    assert_eq!(h.remote_id("a", "renamed.txt"), id);
    h.local("a")
        .rename("renamed.txt.dsync", "folder/renamed.txt.dsync");
    h.converge("a").await;
    assert_eq!(h.remote_id("a", "folder/renamed.txt"), id);
    assert_eq!(h.requests("a", Endpoint::Download), 0);
    assert_eq!(h.requests("a", Endpoint::UploadChunk), 0);
    h.finish().await;
}

#[tokio::test]
async fn on_demand_interrupted_materialization_recovers_the_durable_request_suite_regular() {
    let mut h = Scenario::new("on-demand-recovery")
        .account(
            "a",
            Seed::new().remote_file("source.bin", b"recoverable content"),
        )
        .launch(Mode::OnDemand)
        .await;
    h.converge("a").await;
    let descriptor = Placeholder::decode(&h.local("a").read("source.bin.dsync")).unwrap();
    let gate = Gate::new();
    h.inject("a", Endpoint::Download, Fault::Hold(gate.clone()), Some(1));
    // Poll the real public request until its transfer reaches the provider barrier,
    // then drop the caller as a desktop process would during shutdown.
    let engine = h.engine.clone();
    {
        let demand = engine.materialize(
            h.acct("a").account.id.clone(),
            descriptor.identity().item_id.clone(),
        );
        tokio::pin!(demand);
        tokio::select! {
            result = &mut demand => panic!("request finished before its held transfer: {result:?}"),
            _ = h.wait_gate(&gate) => {},
        }
    }
    drop(engine);
    assert!(h.local("a").exists("source.bin.dsync"));
    h.crash_engine().await;
    gate.release();
    h.wait_until("durable materialization completes after reopening", |h| {
        h.local("a").exists("source.bin")
    })
    .await;
    h.converge("a").await;
    assert_eq!(h.local("a").read("source.bin"), b"recoverable content");
    assert!(!h.local("a").exists("source.bin.dsync"));
    assert!(h.api_mutations("a").is_empty());
    h.finish().await;
}

#[tokio::test]
async fn on_demand_deletions_use_the_existing_recoverable_trash_policy_suite_regular() {
    super::super::run_isolated_trash_test(
        concat!(
            module_path!(),
            "::on_demand_deletions_use_the_existing_recoverable_trash_policy_suite_regular"
        ),
        async {
            let h = Scenario::new("on-demand-trash")
                .account(
                    "a",
                    Seed::new()
                        .remote_file("local-delete.txt", b"kept remotely")
                        .remote_file("remote-delete.txt", b"kept in trash"),
                )
                .launch(Mode::OnDemandTrash)
                .await;
            h.converge("a").await;
            let first = h.remote_id("a", "local-delete.txt");
            h.local("a").trash("local-delete.txt.dsync");
            h.converge("a").await;
            assert!(h.remote("a").is_trashed(&first));
            assert_eq!(h.remote("a").read(&first), b"kept remotely");
            let second = h.remote_id("a", "remote-delete.txt");
            h.remote("a").trash(&second);
            h.converge("a").await;
            assert!(!h.local("a").exists("remote-delete.txt.dsync"));
            assert!(h.remote("a").exists(&second));
            assert_eq!(h.requests("a", Endpoint::Download), 0);
            h.finish().await;
        },
    )
    .await;
}

#[tokio::test]
async fn on_demand_location_conflicts_use_existing_choices_without_fetching_content_suite_regular()
{
    use crate::conflicts::{ConflictChoice, ResolveConflictRequest};
    for choice in [ConflictChoice::KeepLocal, ConflictChoice::KeepRemote] {
        let mut h = Scenario::new("on-demand-conflict-choice")
            .account(
                "a",
                Seed::new().remote_file("source.txt", b"remote content"),
            )
            .launch(Mode::OnDemand)
            .await;
        h.converge("a").await;
        let id = h.remote_id("a", "source.txt");
        h.stop("a").await;
        h.local("a").rename("source.txt.dsync", "local.txt.dsync");
        h.remote("a").rename(&id, "remote.txt");
        h.start("a", Mode::OnDemand).await;
        h.settle("a").await;
        let account = h.acct("a").account.id.clone();
        let conflicts = h.engine.list_conflicts(account.clone()).await.unwrap();
        assert_eq!(conflicts.len(), 1);
        let conflict = &conflicts[0];
        assert!(conflict.can_resolve);
        h.engine
            .resolve_conflict(ResolveConflictRequest {
                account_id: account,
                conflict_id: conflict.id.clone(),
                expected_revision: conflict.revision,
                choice,
            })
            .await
            .unwrap();
        h.converge("a").await;
        let name = if choice == ConflictChoice::KeepLocal {
            "local.txt"
        } else {
            "remote.txt"
        };
        assert_eq!(h.remote_id("a", name), id);
        assert!(h.local("a").exists(&format!("{name}.dsync")));
        assert!(conflict.archive_path.join("location.json").is_file());
        assert_eq!(h.requests("a", Endpoint::Download), 0);
        assert_eq!(h.requests("a", Endpoint::UploadChunk), 0);
        h.finish().await;
    }
}

#[tokio::test]
async fn on_demand_cold_activation_waits_for_scoped_identity_after_restart_suite_regular() {
    let mut h = Scenario::new("on-demand-cold-activation")
        .account("a", Seed::new().remote_file("source.txt", b"content"))
        .launch(Mode::OnDemand)
        .await;
    h.converge("a").await;
    h.restart_engine().await;
    let target = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        h.engine
            .materialize_path(h.local("a").path("source.txt.dsync")),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(target, h.local("a").path("source.txt"));
    h.converge("a").await;
    assert_eq!(h.local("a").read("source.txt"), b"content");
    assert!(h
        .engine
        .materialize_path(h.directory.join("outside.dsync"))
        .await
        .is_err());
    h.finish().await;
}

#[tokio::test]
async fn on_demand_initial_collision_never_creates_a_second_representation_suite_regular() {
    let h = Scenario::new("on-demand-existing-content")
        .account(
            "a",
            Seed::new()
                .remote_file("source.txt", b"remote")
                .local_file("source.txt", b"preexisting local"),
        )
        .launch(Mode::OnDemand)
        .await;
    h.settle("a").await;
    assert_eq!(h.local("a").read("source.txt"), b"preexisting local");
    assert!(!h.local("a").exists("source.txt.dsync"));
    assert!(h.api_mutations("a").is_empty());
    assert_eq!(h.requests("a", Endpoint::Download), 0);
    h.finish().await;
}

#[tokio::test]
async fn on_demand_duplicate_names_keep_the_representation_suffix_local_only_suite_regular() {
    let h = Scenario::new("on-demand-duplicate-names")
        .account(
            "a",
            Seed::new()
                .remote_file("photo.jpg", b"first")
                .remote_file("photo.jpg", b"second"),
        )
        .launch(Mode::OnDemand)
        .await;
    let original_ids: std::collections::BTreeSet<_> = h
        .remote("a")
        .children(&h.remote_root("a"))
        .into_iter()
        .filter(|(name, _)| name == "photo.jpg")
        .map(|(_, id)| id)
        .collect();
    h.converge("a").await;
    assert!(h.local("a").exists("photo.jpg.dsync"));
    assert!(h.local("a").exists("photo (1).jpg.dsync"));
    assert_eq!(h.requests("a", Endpoint::Download), 0);
    let items = h.remote("a").children(&h.remote_root("a"));
    let names: std::collections::BTreeSet<_> = items
        .iter()
        .filter(|(_, id)| original_ids.contains(id))
        .map(|(name, _)| name.clone())
        .collect();
    assert_eq!(
        names,
        ["photo.jpg".to_owned(), "photo (1).jpg".to_owned()]
            .into_iter()
            .collect()
    );
    assert_eq!(h.blocker("a"), None);
    h.finish().await;
}
