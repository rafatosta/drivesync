//! Several accounts in one Engine: independence, isolation and coherent global state.
use super::{super::*, bytes};
use crate::sync_view::{Convergence, Summary};

fn two_accounts() -> Scenario {
    Scenario::new("accounts")
        .account(
            "a",
            Seed::new()
                .local_file("shared-name.txt", b"content of A")
                .remote_file("only-a/doc.bin", &bytes(1, 70_000)),
        )
        .account(
            "b",
            Seed::new()
                .local_file("shared-name.txt", b"content of B, longer")
                .remote_file("only-b/doc.bin", &bytes(2, 9_000)),
        )
}

#[tokio::test]
async fn independent_accounts_synchronize_simultaneously_in_isolation_suite_regular() {
    let h = two_accounts().launch(Mode::Plain).await;
    h.converge_all().await;
    let (a, b) = (h.local("a"), h.local("b"));
    assert_ne!(a.root, b.root);
    assert_eq!(a.read("shared-name.txt"), b"content of A");
    assert_eq!(
        b.read("shared-name.txt"),
        b"content of B, longer",
        "equal names in different accounts must never mix"
    );
    assert_eq!(a.read("only-a/doc.bin"), bytes(1, 70_000));
    assert_eq!(b.read("only-b/doc.bin"), bytes(2, 9_000));
    assert!(!a.exists("only-b") && !b.exists("only-a"));
    assert!(!h.remote_has("a", "only-b") && !h.remote_has("b", "only-a"));
    assert_eq!(
        h.remote("a").read(&h.remote_id("a", "shared-name.txt")),
        b"content of A"
    );
    assert_eq!(
        h.remote("b").read(&h.remote_id("b", "shared-name.txt")),
        b"content of B, longer"
    );
    for label in ["a", "b"] {
        assert_eq!(
            h.inventory(label).len(),
            h.local(label).tree().len(),
            "{label}: one Inventory item per synchronized entry"
        );
        assert_eq!(
            h.api_mutations(label).len(),
            2,
            "{label}: one create and one content write for its single local file"
        );
    }
    let databases = std::fs::read_dir(&h.engine.inner.synchronization_directory)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().ends_with(".sqlite3"))
        .count();
    assert_eq!(
        databases, 2,
        "each account owns a separate Inventory database"
    );
    h.wait_until("the global state to be confirmed", |h| {
        h.engine.synchronization_view().state.convergence == Convergence::Confirmed
    })
    .await;
    let global = h.engine.synchronization_view();
    assert_eq!(
        (global.active_accounts, global.state.convergence),
        (2, Convergence::Confirmed)
    );
    assert_eq!(global.state.summary, Summary::Synchronized);
    h.finish().await;
}

#[tokio::test]
async fn an_outage_of_one_account_does_not_hold_back_the_other_suite_extended() {
    let h = two_accounts().launch(Mode::Plain).await;
    h.converge_all().await;
    h.set_unavailable("a", true);
    h.note("a: provider down; local changes on both accounts");
    h.local("a")
        .write("new-a.txt", b"written during a's outage");
    h.local("b").write("new-b.txt", b"written to b");
    h.refresh("a").await;
    h.converge("b").await;
    assert_eq!(
        h.remote("b").read(&h.remote_id("b", "new-b.txt")),
        b"written to b"
    );
    h.wait_until("a's outage to be observed", |h| {
        h.sim.log().iter().any(|l| l.status == 503)
    })
    .await;
    h.wait_until("the Engine to stop claiming convergence for a", |h| {
        h.engine
            .synchronization_view()
            .accounts
            .get(&h.acct("a").account.id)
            .is_some_and(|view| view.state.convergence != Convergence::Confirmed)
    })
    .await;
    assert!(!h.converged("a") && !h.remote_has("a", "new-a.txt"));
    let global = h.engine.synchronization_view();
    let (view_a, view_b) = (
        &global.accounts[&h.acct("a").account.id],
        &global.accounts[&h.acct("b").account.id],
    );
    assert_eq!(
        view_b.state.convergence,
        Convergence::Confirmed,
        "b stays confirmed"
    );
    assert_ne!(
        view_a.state.convergence,
        Convergence::Confirmed,
        "a must not claim convergence: {:?}",
        view_a.state
    );
    assert_ne!(
        global.state.convergence,
        Convergence::Confirmed,
        "the global state must not hide a's outage: {:?}",
        global.state
    );
    assert_ne!(global.state.summary, Summary::Synchronized);
    assert!(global.attention_accounts >= 1);
    h.set_unavailable("a", false);
    h.converge_all().await;
    assert_eq!(
        h.remote("a").read(&h.remote_id("a", "new-a.txt")),
        b"written during a's outage"
    );
    h.wait_until("the global summary to read Synchronized", |h| {
        h.engine.synchronization_view().state.summary == Summary::Synchronized
    })
    .await;
    h.finish().await;
}

#[tokio::test]
async fn a_provider_fault_in_one_account_leaves_the_other_untouched_suite_extended() {
    let mut h = Scenario::new("fault-scope")
        .account("a", Seed::new().local_file("a.bin", &bytes(3, 80_000)))
        .account("b", Seed::new().local_file("b.bin", &bytes(4, 80_000)))
        .prepare()
        .await;
    h.inject("a", Endpoint::UploadChunk, Fault::Status(500), Some(1));
    h.start("a", Mode::Plain).await;
    h.start("b", Mode::Plain).await;
    h.converge_all().await;
    assert_eq!(h.faults_hit("a"), 1);
    assert_eq!(h.faults_hit("b"), 0, "the fault was scoped to a");
    assert_eq!(
        h.requests("b", Endpoint::UploadChunk),
        1,
        "b needed no retry"
    );
    assert_eq!(
        h.remote("a").read(&h.remote_id("a", "a.bin")),
        bytes(3, 80_000)
    );
    assert_eq!(
        h.remote("b").read(&h.remote_id("b", "b.bin")),
        bytes(4, 80_000)
    );
    h.finish().await;
}

#[tokio::test]
async fn stopping_one_account_leaves_the_other_running_suite_regular() {
    let h = two_accounts().launch(Mode::Plain).await;
    h.converge_all().await;
    h.stop("a").await;
    h.note("a is stopped; both sides change");
    h.local("a").write("while-stopped.txt", b"a");
    h.local("b").write("while-running.txt", b"b");
    h.converge("b").await;
    assert!(
        !h.remote_has("a", "while-stopped.txt"),
        "a stopped account must not synchronize"
    );
    assert_eq!(
        h.status("a").map(|s| s.state),
        Some(SynchronizationState::Stopped),
        "a stopped account must report Stopped"
    );
    h.finish().await;
}
