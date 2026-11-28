use super::*;
use crate::{
    detectors::ObservationCoverage,
    inventory::models::InventoryLookupStatus,
    models::{AccountId, Checksum, FileState, SyncRootId},
    orchestrator::analyzer::tests::{fixture, initial_local, initial_pair},
};
use std::hint::black_box;

fn scope(file: &File) -> Scope {
    Scope {
        account: file.identity.account_id.clone(),
        root: file.identity.sync_root_id.clone(),
    }
}

fn item(file: &File) -> SynchronizationItem {
    SynchronizationItem {
        item_id: file.identity.item_id.clone(),
        local_path: file.local.path.clone(),
        display_name: None,
        remote_id: file.identity.remote_id.clone(),
    }
}

fn checksum(value: &str) -> Evidence<Checksum> {
    Evidence::Known(Checksum {
        algorithm: "sha256".into(),
        value: value.into(),
    })
}

fn run(inbox: &ActivityInbox, file: &File) -> Decision {
    inbox
        .analyze(file, item(file), ActivityContext::default())
        .0
}

fn workload() -> [File; 8] {
    let no_op = fixture();
    let mut incomplete = no_op.clone();
    incomplete.local.checksum = Evidence::NotCollected;
    incomplete.local.size = Evidence::NotCollected;
    let mut pending = no_op.clone();
    pending.local.state = FileState::Absent;
    pending.observations.local_coverage = ObservationCoverage::Partial;
    let mut ready = no_op.clone();
    ready.local.checksum = checksum("edited");
    let mut conflict = ready.clone();
    conflict.remote.checksum = checksum("other-edit");
    let mut missing_version = ready.clone();
    missing_version.remote.version = Evidence::NotCollected;
    let mut ambiguous = no_op.clone();
    ambiguous.inventory_lookup = InventoryLookupStatus::Ambiguous;
    [
        no_op,
        incomplete,
        pending,
        ready,
        conflict,
        missing_version,
        ambiguous,
        initial_local(false, false),
    ]
}

#[test]
fn aggregates_functional_decisions_with_exclusive_outcomes_and_complementary_dimensions() {
    let cases = workload();
    let inbox = ActivityInbox::with_trace(scope(&cases[0]), false);
    for file in cases.iter().chain(&cases) {
        assert_eq!(run(&inbox, file), analyze(file));
    }
    let snapshot = inbox.snapshot();
    let totals = snapshot.totals;
    assert_eq!(totals.started, 16);
    assert_eq!(totals.completed, 16);
    assert_eq!(totals.in_progress, 0);
    assert_eq!(totals.interrupted, 0);
    assert_eq!(totals.decisions.values().sum::<u64>(), 16);
    assert_eq!(totals.decisions[&DecisionStatus::NoOp], 2);
    assert_eq!(totals.decisions[&DecisionStatus::Ready], 4);
    assert_eq!(totals.decisions[&DecisionStatus::Defer], 6);
    assert_eq!(totals.decisions[&DecisionStatus::Conflict], 4);
    assert_eq!(
        totals.indeterminate[&(Side::Local, AttributeName::Content)],
        2
    );
    assert_eq!(totals.defer_reasons[&Reason::LocalPresence], 2);
    assert_eq!(totals.defer_reasons[&Reason::BaselineComparison], 2);
    assert_eq!(totals.defer_reasons[&Reason::ExecutionPrecondition], 2);
    assert_eq!(totals.unmet_preconditions[&Check::RemoteVersion], 2);
    assert_eq!(snapshot.last_defer, Some(Reason::ExecutionPrecondition));
    assert_eq!(totals.conflict_dimensions[&ConflictDimension::Content], 2);
    assert_eq!(totals.conflict_reasons[&Reason::Inventory], 2);
    assert_eq!(totals.plans, 4);
    assert_eq!(totals.determined[&OperationAction::UpdateRemoteContent], 2);
    assert_eq!(totals.determined[&OperationAction::RegisterIdentity], 2);
    assert_eq!(totals.determined[&OperationAction::Upload], 2);
    assert_eq!(totals.determined.values().sum::<u64>(), 6);
    assert_eq!(totals.latency.iter().sum::<u64>(), totals.completed);
    let last = snapshot.last.unwrap();
    assert_eq!(last.status, DecisionStatus::Ready);
    assert_eq!(last.analysis.item.display, item(&cases[7]));
    assert_eq!(last.completed_count, 16);
}

#[test]
fn adoption_without_authorization_and_invalid_and_unsupported_inputs_have_distinct_outcomes() {
    use crate::synchronization::SynchronizationProjectionIssue;
    let mut adoption = initial_pair(false);
    let authorized = adoption.clone();
    adoption.initial_association_authorized = false;
    let mut invalid = fixture();
    invalid.inventory_revision = None;
    let mut unsupported = fixture();
    unsupported.environment.projection_issue = Some(SynchronizationProjectionIssue::DriveShortcut);
    let inbox = ActivityInbox::with_trace(scope(&adoption), false);
    for file in [&authorized, &adoption, &invalid, &unsupported] {
        assert_eq!(run(&inbox, file), analyze(file));
    }
    let totals = inbox.snapshot().totals;
    assert_eq!(totals.decisions[&DecisionStatus::Adopt], 2);
    assert_eq!(totals.decisions[&DecisionStatus::InvalidInput], 1);
    assert_eq!(totals.decisions[&DecisionStatus::Unsupported], 1);
    assert_eq!(totals.inconsistencies[&Check::InventoryLookup], 1);
    assert_eq!(totals.plans, 1);
    assert_eq!(totals.determined[&OperationAction::Adopt], 1);
    assert!(totals.defer_reasons.is_empty() && totals.conflict_reasons.is_empty());
}

#[test]
fn lifecycle_preserves_last_completed_item_and_retires_interrupted_work() {
    let file = fixture();
    let inbox = ActivityInbox::with_trace(scope(&file), false);
    assert_eq!(run(&inbox, &file).status, DecisionStatus::NoOp);
    let completed = inbox.snapshot().last.unwrap();

    let guard = inbox
        .begin(&file, item(&file), ActivityContext::default())
        .unwrap();
    let snapshot = inbox.snapshot();
    assert!(snapshot.state == State::Running);
    assert_eq!(snapshot.totals.in_progress, 1);
    assert_eq!(snapshot.current.len(), 1);
    assert_eq!(
        snapshot.last.unwrap().analysis.reference,
        completed.analysis.reference
    );
    let current = &snapshot.current[0];
    assert!(current.started >= completed.at);
    assert_ne!(current.reference, completed.analysis.reference);

    drop(guard);
    let retired = inbox.snapshot();
    assert!(retired.state == State::Idle);
    assert!(retired.current.is_empty());
    assert!(retired.revision > snapshot.revision && retired.at >= snapshot.at);
    assert_eq!(retired.last_interrupted.unwrap().0, current.reference);
    assert_eq!(retired.totals.interrupted, 1);
    assert_eq!(retired.totals.completed, 1);
}

#[test]
fn scope_and_session_filter_references_and_reject_late_updates() {
    let file = fixture();
    let original = ActivityInbox::with_trace(scope(&file), false);
    run(&original, &file);
    let old = original.snapshot().last.unwrap().analysis.reference.clone();
    let next = ActivityInbox::with_trace(scope(&file), false);
    let mut other_account = file.clone();
    other_account.identity.account_id = AccountId("other-account".into());
    let mut other_root = file.clone();
    other_root.identity.sync_root_id = SyncRootId("other-root".into());
    for other in [&other_account, &other_root] {
        assert_eq!(run(&next, other), analyze(other));
    }
    assert_eq!(next.snapshot().totals.started, 0);
    let related = ActivityReference {
        module: ActivityModule::Detectors,
        producer: 42,
        session: 16,
        ..old.clone()
    };
    let guard = next
        .begin(
            &file,
            item(&file),
            ActivityContext {
                parent: Some(old.clone()),
                correlation: Some(CorrelationReference(related.clone())),
            },
        )
        .unwrap();
    let active = next.snapshot();
    assert!(active.current[0].context.parent.is_none());
    assert_eq!(
        active.current[0].context.correlation,
        Some(CorrelationReference(related))
    );
    assert_ne!(active.session, old.session);
    assert_eq!(active.current[0].reference.id, old.id);

    next.close();
    let closed = next.snapshot();
    assert!(closed.state == State::Closed);
    assert!(closed.current.is_empty());
    assert_eq!(closed.totals.in_progress, 0);
    assert_eq!(closed.totals.interrupted, 1);
    assert!(guard.complete(&analyze(&file)).is_none());
    assert_eq!(run(&next, &file), analyze(&file));
    assert_eq!(next.snapshot().revision, closed.revision);
    assert_eq!(original.snapshot().totals.completed, 1);
}

#[test]
fn concurrent_producers_complete_when_the_active_view_is_saturated() {
    let file = fixture();
    let inbox = ActivityInbox::with_trace(scope(&file), false);
    let workers = ACTIVE_LIMIT + 4;
    let count = std::sync::Barrier::new(workers + 1);
    let release = std::sync::Barrier::new(workers + 1);
    std::thread::scope(|threads| {
        for _ in 0..workers {
            threads.spawn(|| {
                let guard = inbox
                    .begin(&file, item(&file), ActivityContext::default())
                    .unwrap();
                count.wait();
                release.wait();
                assert!(guard.complete(&analyze(&file)).is_some());
            });
        }
        count.wait();
        let active = inbox.snapshot();
        release.wait();
        assert_eq!(active.current.len(), ACTIVE_LIMIT);
        assert_eq!(active.totals.in_progress, workers as u64);
        assert_eq!(active.totals.omitted, 4);
    });
    let snapshot = inbox.snapshot();
    assert!(snapshot.state == State::Idle);
    assert!(snapshot.current.is_empty());
    assert_eq!(snapshot.totals.completed, workers as u64);
    assert_eq!(
        snapshot.totals.decisions[&DecisionStatus::NoOp],
        workers as u64
    );
}

#[tokio::test]
async fn notifications_coalesce_without_consumer_backpressure_and_close_is_immediate() {
    let file = fixture();
    let inbox = ActivityInbox::with_trace(scope(&file), false);
    run(&inbox, &file);
    inbox.changed().await;
    let observed = inbox.snapshot();

    for _ in 0..64 {
        run(&inbox, &file);
    }
    tokio::time::sleep(INTERVAL).await;
    inbox.publish_pending();
    tokio::time::timeout(Duration::from_secs(1), inbox.changed())
        .await
        .unwrap();
    let published = inbox.snapshot();
    assert_eq!(published.totals.completed, 65);
    inbox.close();
    tokio::time::timeout(Duration::from_secs(1), inbox.changed())
        .await
        .unwrap();
    let closed = inbox.snapshot();
    assert!(closed.state == State::Closed);
    assert_eq!(closed.totals.completed, 65);
    assert!(closed.revision > observed.revision);
    assert_eq!(closed.publications, published.publications + 1);
    assert!(closed.publications < closed.revision);
    assert!(closed.coalesced > 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "release-mode Analyzer observability comparison"]
async fn benchmark_analyzer_observability() {
    const ITERATIONS: usize = 80_000;
    const WARMUP: usize = 8_000;
    const ROUNDS: usize = 5;

    #[derive(Clone, Copy, Debug)]
    enum Mode {
        Pure,
        Producer,
        Snapshots,
        Trace,
    }

    let cases = workload();
    let second = cases.clone().map(|mut file| {
        file.identity.sync_root_id = SyncRootId("benchmark-other-root".into());
        file
    });
    let run_mode = |mode: Mode, count: usize| {
        let cases = &cases;
        let second = &second;
        async move {
            let first = ActivityInbox::with_trace(scope(&cases[0]), matches!(mode, Mode::Trace));
            let second_inbox =
                ActivityInbox::with_trace(scope(&second[0]), matches!(mode, Mode::Trace));
            let mut readers = Vec::new();
            let (done, _) = tokio::sync::watch::channel(false);
            if matches!(mode, Mode::Snapshots | Mode::Trace) {
                for inbox in [first.clone(), second_inbox.clone()] {
                    let mut stop = done.subscribe();
                    readers.push(tokio::spawn(async move {
                        let mut reads = 0;
                        let mut tick = tokio::time::interval(Duration::from_millis(100));
                        loop {
                            tokio::select! {
                                _ = stop.changed() => break,
                                _ = inbox.changed() => {
                                    black_box(inbox.snapshot());
                                    reads += 1;
                                    inbox.consume();
                                }
                                _ = tick.tick() => inbox.publish_pending(),
                            }
                        }
                        reads
                    }));
                }
            }
            let mut latencies = Vec::with_capacity(count);
            let start = Instant::now();
            for i in 0..count {
                let select = i % cases.len();
                let (file, inbox) = if (i / cases.len()).is_multiple_of(2) {
                    (&cases[select], &first)
                } else {
                    (&second[select], &second_inbox)
                };
                let before = Instant::now();
                if matches!(mode, Mode::Pure) {
                    black_box(analyze(black_box(file)));
                } else {
                    black_box(run(inbox, black_box(file)));
                }
                latencies.push(before.elapsed().as_nanos());
            }
            let elapsed = start.elapsed();
            first.close();
            second_inbox.close();
            done.send_replace(true);
            let mut reads = 0;
            for reader in readers {
                reads += reader.await.unwrap();
            }
            if matches!(mode, Mode::Trace) {
                first.consume();
                second_inbox.consume();
            }
            let publications = first.snapshot().publications + second_inbox.snapshot().publications;
            latencies.sort_unstable();
            println!(
                "{mode:?} n={count} elapsed_ms={:.2} per_s={:.0} p50_ns={} p95_ns={} p99_ns={} snapshots={reads} publications={publications}",
                elapsed.as_secs_f64() * 1_000.0,
                count as f64 / elapsed.as_secs_f64(),
                latencies[count / 2],
                latencies[95 * count / 100],
                latencies[99 * count / 100],
            );
        }
    };

    let modes = [Mode::Pure, Mode::Producer, Mode::Snapshots, Mode::Trace];
    for mode in modes {
        run_mode(mode, WARMUP).await;
    }
    for round in 0..ROUNDS {
        for i in 0..modes.len() {
            let offset = if round.is_multiple_of(2) {
                i
            } else {
                modes.len() - 1 - i
            };
            run_mode(modes[(round / 2 + offset) % modes.len()], ITERATIONS).await;
        }
    }
}
