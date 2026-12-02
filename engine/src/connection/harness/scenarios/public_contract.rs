//! Public Engine view, subscription and audit contracts over the real Harness Engine.
use super::super::*;
use crate::sync_view::{ActionKind, ActivityState, Convergence, Lifecycle, StepKind, Summary};

#[tokio::test]
async fn empty_and_configured_unstarted_engine_publish_inactive_roster() {
    let empty = Scenario::new("public-empty").prepare().await;
    let view = empty.engine.synchronization_view();
    assert!(view.accounts.is_empty());
    assert_eq!(view.active_accounts, 0);
    assert_eq!(view.state.lifecycle, Lifecycle::NotStarted);
    assert_eq!(view.state.convergence, Convergence::Unverified);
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
async fn public_subscriptions_follow_start_convergence_stop_and_restart() {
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
async fn public_audit_agrees_with_material_and_inventory_after_convergence() {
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
async fn public_operation_view_scopes_a_held_upload_and_exposes_stage_progress() {
    let mut h = Scenario::new("public-operation")
        .account("a", Seed::new().local_file("large.bin", &vec![5; 350_000]))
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
    h.wait_until("the public upload action to be published", |h| {
        h.engine
            .account_synchronization_view(&id)
            .and_then(|view| view.root.clone())
            .is_some_and(|root| root.actions.iter().any(|a| a.kind == ActionKind::Upload))
    })
    .await;
    let view = h.engine.account_synchronization_view(&id).unwrap();
    let root = view.root.as_ref().expect("running root is published");
    let action = root
        .actions
        .iter()
        .find(|a| a.kind == ActionKind::Upload)
        .expect("upload is observable");
    assert_eq!(action.account, id);
    assert_eq!(action.root, root.root);
    assert!(action
        .steps
        .iter()
        .any(|step| step.kind == StepKind::Transfer));
    assert!(matches!(
        action.state,
        ActivityState::Running | ActivityState::Waiting(_)
    ));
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
    h.finish().await;
}
