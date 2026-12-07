//! Public Engine view, subscription and audit contracts over the real Harness Engine.
use super::super::*;
use crate::sync_view::{
    ActionKind, ActivityState, Convergence, Coverage, Lifecycle, StepKind, Summary, Unit,
};

#[tokio::test]
async fn empty_and_configured_unstarted_engine_publish_inactive_roster_suite_regular() {
    let empty = Scenario::new("public-empty").prepare().await;
    let view = empty.engine.synchronization_view();
    assert!(view.accounts.is_empty());
    assert_eq!(view.active_accounts, 0);
    assert_eq!(view.state.lifecycle, Lifecycle::NotStarted);
    assert_eq!(view.state.convergence, Convergence::Unverified);
    assert_eq!(view.progress, Coverage::Unavailable);
    empty.finish().await;

    let configured = Scenario::new("public-unstarted")
        .account("a", Seed::new())
        .prepare()
        .await;
    let account = configured
        .engine
        .account_synchronization_view(&configured.acct("a").account.id)
        .expect("configured account is published before worker start");
    assert!(account.state.available);
    assert_eq!(account.state.lifecycle, Lifecycle::NotStarted);
    assert_eq!(account.state.summary, Summary::NotStarted);
    assert_eq!(account.state.convergence, Convergence::Unverified);
    assert!(account.root.is_none());
    assert_ne!(account.state.convergence, Convergence::Confirmed);
    assert_eq!(configured.engine.synchronization_view().accounts.len(), 1);
    configured.finish().await;
}

#[tokio::test]
async fn public_subscriptions_follow_start_convergence_stop_and_restart_suite_regular() {
    let mut h = Scenario::new("public-subscriptions")
        .account(
            "a",
            Seed::new().local_file("evidence.txt", b"material evidence"),
        )
        .prepare()
        .await;
    let id = h.acct("a").account.id.clone();
    let mut global = h.engine.subscribe_synchronization_view();
    let mut account = h
        .engine
        .subscribe_account_synchronization_view(&id)
        .expect("known account subscription");
    let initial = account.current();
    assert_eq!(initial.state.lifecycle, Lifecycle::NotStarted);
    assert!(h
        .engine
        .subscribe_account_synchronization_view(&AccountId("missing".into()))
        .is_none());

    h.start("a", Mode::Plain).await;
    h.converge("a").await;
    h.wait_until("public subscriptions to publish the active root", |_| {
        account.current().root.is_some()
            && global
                .current()
                .accounts
                .get(&id)
                .is_some_and(|a| a.root.is_some())
    })
    .await;
    let sample = account.current();
    let root = sample.root.as_ref().expect("active scope has root sample");
    assert_eq!(sample.account, id);
    assert_eq!(root.account, id);
    assert_eq!(root.state.lifecycle, Lifecycle::Active);
    assert_eq!(root.state.convergence, Convergence::Confirmed);
    assert!(root.audit.as_ref().is_some_and(|audit| audit.current));
    assert_eq!(global.current().active_accounts, 1);

    h.stop("a").await;
    h.wait_until("the account channel to publish stop", |_| {
        account.current().state.lifecycle == Lifecycle::Closed
    })
    .await;
    h.start("a", Mode::Plain).await;
    h.converge("a").await;
    h.wait_until(
        "the surviving account subscription to publish the new session",
        |_| {
            account
                .current()
                .root
                .as_ref()
                .is_some_and(|new| new.session != root.session)
        },
    )
    .await;
    assert!(account.current().revision >= sample.revision);
    assert!(global.current().revision > 0);
    drop(account);
    drop(global);
    h.finish().await;
}

#[tokio::test]
async fn public_latest_value_subscriptions_are_independent_and_survive_unobserved_work_suite_extended(
) {
    let mut h = Scenario::new("public-subscription-fanout")
        .account("a", Seed::new().local_file("base.txt", b"base"))
        .prepare()
        .await;
    let id = h.acct("a").account.id.clone();
    let mut global_a = h.engine.subscribe_synchronization_view();
    let mut global_b = h.engine.subscribe_synchronization_view();
    let mut account_a = h
        .engine
        .subscribe_account_synchronization_view(&id)
        .unwrap();
    let mut account_b = h
        .engine
        .subscribe_account_synchronization_view(&id)
        .unwrap();
    let dropped = h
        .engine
        .subscribe_account_synchronization_view(&id)
        .unwrap();
    drop(dropped);
    h.start("a", Mode::Plain).await;
    h.converge("a").await;
    let current_global = h.engine.synchronization_view();
    let current_account = h.engine.account_synchronization_view(&id).unwrap();
    assert_eq!(global_a.current().revision, current_global.revision);
    assert_eq!(global_b.current().revision, current_global.revision);
    assert_eq!(account_a.current().revision, current_account.revision);
    assert_eq!(account_b.current().revision, current_account.revision);

    h.local("a")
        .write("unobserved.txt", b"without external subscribers");
    h.converge("a").await;
    let after_unobserved_work = h.engine.account_synchronization_view(&id).unwrap();
    let mut late = h
        .engine
        .subscribe_account_synchronization_view(&id)
        .unwrap();
    assert_eq!(late.current().revision, after_unobserved_work.revision);
    assert_eq!(
        h.remote("a").read(&h.remote_id("a", "unobserved.txt")),
        b"without external subscribers"
    );
    assert_eq!(
        global_a.current().accounts[&id].revision,
        after_unobserved_work.revision
    );
    assert_eq!(account_a.current().revision, account_b.current().revision);
    drop(account_a);
    assert_eq!(account_b.current().revision, after_unobserved_work.revision);
    h.finish().await;
}

#[tokio::test]
async fn public_audit_agrees_with_material_and_inventory_after_convergence_suite_regular() {
    let contents = vec![9; 73_000];
    let h = Scenario::new("public-audit")
        .account("a", Seed::new().local_file("audited.bin", &contents))
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    assert_eq!(
        h.remote("a").read(&h.remote_id("a", "audited.bin")),
        contents
    );
    assert_eq!(h.inventory("a").len(), h.local("a").tree().len());

    let result = h
        .engine
        .synchronization_audit(h.acct("a").account.id.clone())
        .await
        .expect("running account can audit its captured horizon");
    assert_eq!(result.roots, h.acct("a").request());
    assert!(result.initial_complete && result.coverage_complete);
    assert_eq!(result.local_entries, result.remote_entries);
    assert_eq!(result.local_entries, result.inventory_items);
    assert_eq!(result.converged_items, result.inventory_items);
    assert_eq!(result.unconfirmed_operations, 0);
    assert_eq!(result.unresolved_conflicts, 0);
    h.finish().await;
}

#[tokio::test]
async fn public_audit_reports_provider_outage_and_recovers_after_availability_returns_suite_extended(
) {
    let h = Scenario::new("public-audit-outage")
        .account("a", Seed::new().remote_file("known.txt", b"known"))
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    let id = h.acct("a").account.id.clone();
    let confirmed = h.engine.account_synchronization_view(&id).unwrap();
    assert_eq!(
        confirmed.root.as_ref().unwrap().state.convergence,
        Convergence::Confirmed
    );
    h.set_unavailable("a", true);
    let audit = h.engine.synchronization_audit(id.clone()).await;
    let audit = audit
        .expect("the API may audit its already captured source horizon during a transient outage");
    assert!(audit.initial_complete && audit.coverage_complete);
    assert_eq!(audit.local_entries, audit.remote_entries);
    let during = h.engine.account_synchronization_view(&id).unwrap();
    assert_eq!(
        during.root.as_ref().unwrap().state.convergence,
        Convergence::Confirmed,
        "the prior published proof remains tied to the captured horizon during a transient outage"
    );
    h.set_unavailable("a", false);
    let audit = h
        .engine
        .synchronization_audit(id)
        .await
        .expect("audit recovers after provider returns");
    assert!(audit.initial_complete && audit.coverage_complete);
    assert_eq!(audit.unconfirmed_operations, 0);
    assert_eq!(audit.local_entries, audit.remote_entries);
    h.finish().await;
}

#[tokio::test]
async fn public_operation_view_scopes_a_held_upload_and_exposes_stage_progress_suite_regular() {
    let mut h = Scenario::new("public-operation")
        .account("a", Seed::new().local_file("large.bin", &vec![5; 350_000]))
        .prepare()
        .await;
    let id = h.acct("a").account.id.clone();
    let mut global = h.engine.subscribe_synchronization_view();
    let gate = Gate::new();
    h.inject(
        "a",
        Endpoint::UploadChunk,
        Fault::HoldAfterApply(gate.clone()),
        Some(1),
    );
    h.start("a", Mode::Plain).await;
    h.wait_gate(&gate).await;
    h.wait_until("the public upload action to be published", |h| {
        h.engine
            .account_synchronization_view(&id)
            .and_then(|view| view.root.clone())
            .is_some_and(|root| {
                root.actions.iter().any(|a| {
                    a.kind == ActionKind::Upload
                        && a.steps.iter().any(|step| {
                            step.kind == StepKind::Transfer
                                && step
                                    .progress
                                    .quantities
                                    .iter()
                                    .any(|q| q.unit == Unit::BytesSubmitted)
                        })
                })
            })
    })
    .await;
    let view = h.engine.account_synchronization_view(&id).unwrap();
    let root = view.root.as_ref().expect("running root is published");
    let action = root
        .actions
        .iter()
        .find(|a| a.kind == ActionKind::Upload)
        .expect("upload is observable");
    let action_id = action.id;
    assert_eq!(action.account, id);
    assert_eq!(action.root, root.root);
    let global_sample = global.current();
    let global_action = global_sample.accounts[&id]
        .root
        .as_ref()
        .unwrap()
        .actions
        .iter()
        .find(|candidate| candidate.kind == ActionKind::Upload)
        .expect("global and account views expose the same upload");
    assert_eq!(global_action.id, action_id);
    assert!(action
        .steps
        .iter()
        .any(|step| step.kind == StepKind::Transfer));
    assert!(matches!(
        action.state,
        ActivityState::Running | ActivityState::Waiting(_)
    ));
    let transfer = action
        .steps
        .iter()
        .find(|step| step.kind == StepKind::Transfer)
        .expect("held upload exposes its transfer stage");
    let submitted = transfer
        .progress
        .quantities
        .iter()
        .find(|quantity| quantity.unit == Unit::BytesSubmitted)
        .expect("upload transfer publishes submitted-byte progress");
    let expected_coverage = if transfer
        .progress
        .quantities
        .iter()
        .all(|quantity| quantity.total.is_some())
    {
        Coverage::Determined
    } else {
        Coverage::Partial
    };
    assert_eq!(transfer.progress.coverage, expected_coverage);
    assert_eq!(transfer.progress.primary, Some(*submitted));
    assert_eq!(submitted.total, Some(350_000));
    assert!(submitted.processed <= submitted.total.unwrap());
    for quantity in action.progress.quantities.iter().chain(
        action
            .steps
            .iter()
            .flat_map(|s| s.progress.quantities.iter()),
    ) {
        if let Some(total) = quantity.total {
            assert!(
                quantity.processed <= total,
                "bounded public quantity {:?}: {} / {}",
                quantity.unit,
                quantity.processed,
                total
            );
        }
    }
    assert_ne!(root.state.lifecycle, Lifecycle::NotStarted);
    gate.release();
    h.converge("a").await;
    assert_eq!(
        h.remote("a").read(&h.remote_id("a", "large.bin")),
        vec![5; 350_000]
    );
    assert_eq!(h.inventory("a").len(), 1);
    let completed = h.engine.account_synchronization_view(&id).unwrap();
    assert!(
        completed
            .root
            .as_ref()
            .unwrap()
            .recent
            .iter()
            .any(|result| result.id == action_id),
        "the public action keeps its identity in the completed result"
    );
    h.finish().await;
}

#[tokio::test]
async fn public_operation_view_scopes_a_held_download_and_confirms_received_bytes_suite_regular() {
    let contents = vec![17; 350_000];
    let mut h = Scenario::new("public-download")
        .account("a", Seed::new().remote_file("large.bin", &contents))
        .prepare()
        .await;
    let id = h.acct("a").account.id.clone();
    let remote_id = h.remote_id("a", "large.bin");
    let gate = Gate::new();
    h.inject("a", Endpoint::Download, Fault::Hold(gate.clone()), Some(1));
    h.start("a", Mode::Plain).await;
    h.wait_gate(&gate).await;
    h.wait_until("the public download action to be published", |h| {
        h.engine
            .account_synchronization_view(&id)
            .and_then(|v| v.root.clone())
            .is_some_and(|root| {
                root.actions.iter().any(|a| {
                    a.kind == ActionKind::Download
                        && a.current_step()
                            .is_some_and(|step| step.kind == StepKind::PrepareTransfer)
                })
            })
    })
    .await;
    let view = h.engine.account_synchronization_view(&id).unwrap();
    let root = view.root.as_ref().unwrap();
    let action = root
        .actions
        .iter()
        .find(|a| a.kind == ActionKind::Download)
        .unwrap();
    assert_eq!(action.account, id);
    assert_eq!(action.root, root.root);
    assert!(matches!(
        action.state,
        ActivityState::Running | ActivityState::Waiting(_)
    ));
    let current = action.current_step().expect("download has a current stage");
    assert_eq!(current.kind, StepKind::PrepareTransfer);
    assert_eq!(current.progress.coverage, Coverage::Indeterminate);
    assert!(current.progress.quantities.is_empty());
    assert!(
        !h.local("a").exists("large.bin"),
        "held response must not publish final file early"
    );
    gate.release();
    h.converge("a").await;
    assert_eq!(h.local("a").read("large.bin"), contents);
    assert_eq!(h.remote("a").read(&remote_id), contents);
    assert_eq!(h.inventory("a").len(), 1);
    h.finish().await;
}

#[tokio::test]
async fn public_audit_rejects_an_unconfirmed_effect_then_confirms_recovered_operation_suite_extended(
) {
    let contents = vec![23; 90_000];
    let mut h = Scenario::new("public-audit-unconfirmed")
        .account("a", Seed::new().local_file("held.bin", &contents))
        .prepare()
        .await;
    let id = h.acct("a").account.id.clone();
    let gate = Gate::new();
    h.inject(
        "a",
        Endpoint::UploadChunk,
        Fault::HoldAfterApply(gate.clone()),
        Some(1),
    );
    h.start("a", Mode::Plain).await;
    h.wait_gate(&gate).await;
    // Prevent recovery from confirming the applied creation before the audit samples it.
    let remote_id = h.remote_id("a", "held.bin");
    h.inject_for(
        "a",
        Endpoint::Metadata,
        &remote_id,
        Fault::Status(503),
        None,
    );
    h.wait_until("the applied upload to be persisted", |h| {
        h.observe_inventory("a").is_ok_and(|items| {
            items.iter().flat_map(|i| &i.pending_operations).any(|op| {
                matches!(
                    op.state,
                    crate::inventory::models::OperationState::AppliedUnconfirmed
                )
            })
        })
    })
    .await;
    // Waiting status is a latest-value observation, not a producer-quiescence barrier.
    h.stop_sources("a").await;
    let before = h.inventory("a");
    assert!(before
        .iter()
        .flat_map(|i| &i.pending_operations)
        .any(|op| matches!(
            op.state,
            crate::inventory::models::OperationState::AppliedUnconfirmed
        )));
    assert_eq!(h.remote("a").read(&h.remote_id("a", "held.bin")), contents);
    let audit = h
        .engine
        .synchronization_audit(id)
        .await
        .expect("the API can report an incomplete captured audit");
    assert!(!audit.initial_complete);
    // Complete source coverage does not imply that an applied effect is confirmed.
    if audit.coverage_complete {
        assert_eq!(audit.local_entries, 1);
        assert_eq!(audit.remote_entries, 1);
    }
    // Partial captured coverage need not have equal cardinalities on the two sources.
    assert!(audit.local_entries <= 1 && audit.remote_entries <= 1);
    assert_eq!(audit.inventory_items, 1);
    assert_eq!(h.local("a").read("held.bin"), contents);
    assert_eq!(h.remote("a").read(&remote_id), contents);
    assert!(h
        .inventory("a")
        .iter()
        .flat_map(|item| &item.pending_operations)
        .any(|operation| {
            matches!(
                operation.state,
                crate::inventory::models::OperationState::AppliedUnconfirmed
            )
        }));
    assert!(audit.unconfirmed_operations > 0);
    h.clear_faults();
    h.restart_engine().await;
    h.converge("a").await;
    h.stop_sources("a").await;
    let audit = h
        .engine
        .synchronization_audit(h.acct("a").account.id.clone())
        .await
        .expect("recovered effect is auditable");
    assert!(audit.initial_complete && audit.coverage_complete);
    assert_eq!(audit.unconfirmed_operations, 0);
    assert_eq!(audit.local_entries, 1);
    assert_eq!(audit.remote_entries, 1);
    assert_eq!(audit.inventory_items, 1);
    assert_eq!(audit.local_entries, audit.remote_entries);
    assert_eq!(audit.local_entries, audit.inventory_items);
    h.finish().await;
}

#[tokio::test]
async fn per_item_states_preserve_independent_proofs_and_aggregate_folders_suite_regular() {
    use crate::sync_view::ItemState;
    let h = Scenario::new("per-item-conflicts")
        .account(
            "a",
            Seed::new()
                .local_file("d/conflict.txt", b"base")
                .local_file("d/safe.txt", b"safe"),
        )
        .account("b", Seed::new().local_file("other.txt", b"other"))
        .launch(Mode::Plain)
        .await;
    h.converge("a").await;
    h.converge("b").await;
    let account = h.acct("a").account.id.clone();
    let initial = h
        .engine
        .item_synchronization_states(account.clone())
        .await
        .unwrap()
        .unwrap();
    assert!(initial.stable);
    assert!(initial.items.iter().all(|item| item.availability
        == if item.kind == Some(crate::models::FileKind::Directory) {
            crate::models::ContentAvailability::NotApplicable
        } else {
            crate::models::ContentAvailability::Local
        }));
    assert!(
        initial
            .items
            .iter()
            .all(|i| i.state == ItemState::Synchronized),
        "{initial:?}"
    );
    h.local("a").write("d/conflict.txt", b"local");
    h.remote("a")
        .modify(&h.remote_id("a", "d/conflict.txt"), b"remote");
    h.settle("a").await;
    h.observe_cycles("a", 3).await;
    // A subscription boundary is not an atomic per-item catalog sample. Wait for the
    // unchanged sibling's current evidence; a transient Unverified sample is correct.
    let view = tokio::time::timeout_at(h.deadline, async {
        loop {
            let sample = h
                .engine
                .item_synchronization_states(account.clone())
                .await
                .unwrap()
                .unwrap();
            if sample.items.iter().any(|i| {
                i.item.local_path.as_deref() == Some(std::path::Path::new("d/safe.txt"))
                    && i.state == ItemState::Synchronized
            }) {
                break sample;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("current independent item proof within the Harness deadline");
    let get = |path: &str| {
        view.items
            .iter()
            .find(|i| {
                i.item
                    .local_path
                    .as_ref()
                    .is_some_and(|p| p == std::path::Path::new(path))
            })
            .unwrap()
    };
    assert_eq!(get("d/conflict.txt").state, ItemState::Conflict);
    assert_eq!(
        get("d/conflict.txt").availability,
        crate::models::ContentAvailability::Local
    );
    assert_eq!(get("d/safe.txt").state, ItemState::Synchronized);
    assert_eq!(get("d").subtree_state, Some(ItemState::Conflict));
    assert!(view.items.iter().all(|i| i.identity.account_id == account));
    let other = h
        .engine
        .item_synchronization_states(h.acct("b").account.id.clone())
        .await
        .unwrap()
        .unwrap();
    assert!(other
        .items
        .iter()
        .all(|i| i.state == ItemState::Synchronized));
    h.finish().await;
}

#[tokio::test]
async fn per_item_query_is_passive_and_never_confirms_a_running_effect_suite_regular() {
    use crate::sync_view::ItemState;
    let mut h = Scenario::new("per-item-held-effect")
        .account("a", Seed::new().local_file("safe.txt", b"safe"))
        .prepare()
        .await;
    let account = h.acct("a").account.id.clone();
    assert!(h
        .engine
        .item_synchronization_states(account.clone())
        .await
        .unwrap()
        .is_none());
    h.start("a", Mode::Plain).await;
    h.converge("a").await;
    let gate = Gate::new();
    h.inject(
        "a",
        Endpoint::UploadChunk,
        Fault::HoldAfterApply(gate.clone()),
        Some(1),
    );
    h.local("a").write("new.txt", b"new");
    h.wait_gate(&gate).await;
    h.stop_sources("a").await;
    let before = h.sim.log().len();
    let view = h
        .engine
        .item_synchronization_states(account.clone())
        .await
        .unwrap()
        .unwrap();
    let item = view
        .items
        .iter()
        .find(|i| {
            i.item
                .local_path
                .as_ref()
                .is_some_and(|p| p.ends_with("new.txt"))
        })
        .unwrap();
    assert_eq!(item.state, ItemState::Synchronizing, "{view:?}");
    assert_eq!(
        h.sim.log().len(),
        before,
        "status query must not contact the provider"
    );
    gate.release();
    h.restart_engine().await;
    h.converge("a").await;
    h.stop("a").await;
    let stopped = h
        .engine
        .item_synchronization_states(account)
        .await
        .unwrap()
        .unwrap();
    assert!(stopped
        .items
        .iter()
        .all(|i| i.state != ItemState::Synchronized));
    h.finish().await;
}

#[tokio::test]
async fn content_availability_tracks_download_without_using_filename_suffix_suite_regular() {
    use crate::models::ContentAvailability;
    let mut h = Scenario::new("content-availability-download")
        .account(
            "a",
            Seed::new().remote_file("ordinary.dsync", b"ordinary file content"),
        )
        .prepare()
        .await;
    let account = h.acct("a").account.id.clone();
    let gate = Gate::new();
    h.inject("a", Endpoint::Download, Fault::Hold(gate.clone()), Some(1));
    h.start("a", Mode::Plain).await;
    h.wait_gate(&gate).await;
    let sample = h
        .engine
        .item_synchronization_states(account.clone())
        .await
        .unwrap()
        .unwrap();
    let item = sample
        .items
        .iter()
        .find(|item| {
            item.identity
                .remote_id
                .as_ref()
                .is_some_and(|id| id.0 == h.remote_id("a", "ordinary.dsync"))
        })
        .unwrap();
    assert_eq!(
        item.availability,
        ContentAvailability::RemoteOnly,
        "{sample:?}"
    );
    gate.release();
    h.converge("a").await;
    let sample = h
        .engine
        .item_synchronization_states(account)
        .await
        .unwrap()
        .unwrap();
    let item = sample
        .items
        .iter()
        .find(|item| {
            item.item.local_path.as_deref() == Some(std::path::Path::new("ordinary.dsync"))
        })
        .unwrap();
    assert_eq!(item.availability, ContentAvailability::Local, "{sample:?}");
    assert_eq!(
        h.local("a").read("ordinary.dsync"),
        b"ordinary file content"
    );
    assert!(h.api_mutations("a").is_empty());
    h.finish().await;
}

#[tokio::test]
async fn execution_failure_details_are_scoped_and_cleared_with_session_suite_regular() {
    let mut h = Scenario::new("public-failure-details")
        .account("a", Seed::new().remote_file("file.bin", b"remote bytes"))
        .account("b", Seed::new())
        .prepare()
        .await;
    h.inject("a", Endpoint::Download, Fault::Status(403), None);
    h.start("a", Mode::Plain).await;
    let a = h.acct("a").account.id.clone();
    let b = h.acct("b").account.id.clone();
    h.wait_until("public execution failure context", |h| {
        !h.engine.synchronization_failure_details(&a).is_empty()
    })
    .await;
    let failures = h.engine.synchronization_failure_details(&a);
    assert!(failures
        .iter()
        .any(|failure| failure.item.local_path.as_deref()
            == Some(std::path::Path::new("file.bin"))
            && failure.code == "PermissionDenied"));
    assert!(h.engine.synchronization_failure_details(&b).is_empty());
    assert!(h
        .engine
        .synchronization_failure_details(&AccountId("missing".into()))
        .is_empty());
    h.stop("a").await;
    h.sim.clear_faults();
    h.start("a", Mode::Plain).await;
    h.converge("a").await;
    assert!(h.engine.synchronization_failure_details(&a).is_empty());
    h.finish().await;
}
