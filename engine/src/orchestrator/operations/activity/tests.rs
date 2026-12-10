use super::*;
use crate::{
    models::{AccountId, OperationAction, ProviderId, RemoteId, SyncRootId},
    orchestrator::operations::models::OperatorConfig,
};
use std::future::pending;

fn config(account: &str, root: &str) -> OperatorConfig {
    OperatorConfig {
        verified_portal_root: false,
        preferences: crate::SynchronizationPreferences {
            confirm_deletions: false,
            ..Default::default()
        },
        account_id: AccountId(account.into()),
        sync_root_id: SyncRootId(root.into()),
        provider_id: ProviderId("google".into()),
        local_root: "/test/root".into(),
        remote_root_id: RemoteId("private-remote".into()),
        expected_root_identity: None,
        initial_association_authorized: false,
        trash_propagation_authorized: false,
    }
}

fn execute(config: &OperatorConfig, execution: &str) -> Span {
    Span::execution(
        config,
        Kind::Execute(OperationAction::Download),
        Some(&Id(execution.into())),
        Some(&ItemId("private-item".into())),
        Phase::Receive,
    )
}

#[tokio::test]
async fn activity_context_uses_a_scoped_operations_identity() {
    let config = config("account", "root");
    let inbox = ActivityInbox::for_config(&config);
    inbox
        .observe(async {
            let root = execute(&config, "execution");
            root.within(async {
                let mut child = Span::start(Phase::PersistEffect, State::Running);
                let context = child.activity_context().unwrap();
                let parent = context.parent.unwrap();
                assert_eq!(parent.module, crate::activity::ActivityModule::Operations);
                assert_eq!(parent.account, config.account_id);
                assert_eq!(parent.root, Some(config.sync_root_id.clone()));
                assert_eq!(parent.producer, parent.session);
                child.finish(Outcome::Complete);
            })
            .await;
        })
        .await;
}

#[tokio::test]
async fn isolates_concurrent_executions_and_mismatched_account_or_root() {
    let a = config("account-one", "root-one");
    let other_root = config("account-one", "root-two");
    let other_account = config("account-two", "root-one");
    let inbox = ActivityInbox::for_config(&a);
    let second = ActivityInbox::for_config(&other_root);
    let third = ActivityInbox::for_config(&other_account);
    let check = |records: Vec<Activity>, config: &OperatorConfig, expected: &[&str]| {
        assert_eq!(records.len(), expected.len() * 2);
        let mut executions = Vec::new();
        for [root, child] in records.as_chunks::<2>().0 {
            assert_eq!(child.parent, Some(root.id));
            assert!(Arc::ptr_eq(&root.execution, &child.execution));
            executions.push(child.execution.id.as_ref().unwrap().0.as_str());
            assert_eq!(child.execution.scope.account, config.account_id);
            assert_eq!(child.execution.scope.root, config.sync_root_id);
        }
        executions.sort_unstable();
        assert_eq!(executions, expected);
    };
    let ready = tokio::sync::Barrier::new(5);
    let released = tokio::sync::Barrier::new(5);
    let execution = |sink: ActivityInbox, scope: OperatorConfig, id: &'static str| {
        let (ready, released) = (&ready, &released);
        async move {
            sink.observe(async {
                let root = execute(&scope, id);
                root.within(async {
                    let mut child = Span::start(Phase::Download, State::Waiting(Wait::Response));
                    ready.wait().await;
                    released.wait().await;
                    child.finish(Outcome::Complete);
                })
                .await;
            })
            .await;
        }
    };
    tokio::join!(
        execution(inbox.clone(), a.clone(), "e1"),
        execution(inbox.clone(), a.clone(), "e2"),
        execution(second.clone(), other_root.clone(), "e1"),
        execution(third.clone(), other_account.clone(), "e1"),
        async {
            ready.wait().await;
            check(inbox.current(), &a, &["e1", "e2"]);
            check(second.current(), &other_root, &["e1"]);
            check(third.current(), &other_account, &["e1"]);
            inbox
                .observe(async {
                    assert!(!execute(&other_root, "crossed").enabled());
                    assert!(!execute(&other_account, "crossed").enabled());
                })
                .await;
            released.wait().await;
        }
    );
    assert!(inbox.current().is_empty());
    assert!(second.current().is_empty());
    assert!(third.current().is_empty());
}

#[tokio::test]
async fn samples_progress_and_waits_and_rejects_late_or_out_of_order_updates() {
    let config = config("account", "root");
    let inbox = ActivityInbox::for_config(&config);
    let next = Progress::Bytes(Bytes {
        total: None,
        received: Some(23),
        written: Some(20),
        ..Bytes::default()
    });
    inbox
        .observe(async {
            let mut root = execute(&config, "execution");
            let download = root.within_sync(|| Span::start(Phase::Download, State::Running));
            let context = download.context.as_ref().unwrap().clone();
            let id = context.parent.unwrap();
            let order = download
                .reporter
                .sample(true, || Update::Progress(next))
                .unwrap();
            download.progress(Progress::Bytes(Bytes::default()), true);
            download.progress(next, false);
            context.channel.update(id, order);
            assert_eq!(
                inbox.current()[1].progress,
                Some(Progress::Bytes(Bytes::default()))
            );
            let wait = download.response(Phase::Download, pending::<()>());
            let mut wait = std::pin::pin!(wait);
            assert!(
                std::future::poll_fn(|cx| Poll::Ready(wait.as_mut().poll(cx)))
                    .await
                    .is_pending()
            );
            assert_eq!(inbox.current()[1].state, State::Waiting(Wait::Response));
            download.progress(next, true);
            let late = download
                .reporter
                .sample(true, || Update::Phase(Phase::Download, State::Running))
                .unwrap();
            // Ending a parent retires the open child and makes both updates and descendants stale.
            root.finish(Outcome::Cancelled);
            context.channel.update(id, late);
            download
                .within_sync(|| assert!(!Span::start(Phase::Checksum, State::Running).enabled()));
            assert!(inbox.current().is_empty());
        })
        .await;
    let mut records = inbox.take_updates();
    let root = records.pop().unwrap();
    let child = records.pop().unwrap();
    assert_eq!(root.state, State::Finished(Outcome::Cancelled));
    assert_eq!(child.state, State::Finished(Outcome::Cancelled));
    assert_eq!(child.progress, Some(next));
    assert!(child.bytes_per_second().is_some());
    assert!(records
        .iter()
        .filter(|r| r.id == child.id)
        .all(|r| r.sequence < child.sequence && r.updated <= child.updated));
}

#[tokio::test]
async fn capacity_and_cancellation_are_independent_of_a_reader() {
    let config = config("account-private", "root-private");
    let inbox = ActivityInbox::for_config(&config);
    inbox
        .observe(async {
            let root = execute(&config, "execution-private");
            root.within(async {
                let mut children = Vec::new();
                for _ in 0..(ACTIVE_LIMIT * 2) {
                    children.push(Span::start(Phase::Download, State::Running));
                }
                assert_eq!(inbox.current().len(), ACTIVE_LIMIT);
                for child in &children {
                    child.phase(Phase::Download, State::Waiting(Wait::Provider));
                    child.phase(Phase::Download, State::Running);
                }
                assert_eq!(inbox.take_updates().len(), UPDATE_LIMIT);
                inbox.close();
                assert!(!Span::start(Phase::Upload, State::Running).enabled());
            })
            .await;
            assert!(!execute(&config, "late").enabled());
        })
        .await;
    assert!(inbox.current().is_empty());
    let mut output = Vec::new();
    inbox.0.as_ref().unwrap().write_to(&mut output).unwrap();
    let trace = String::from_utf8(output).unwrap();
    assert!(trace.contains("Finished(Cancelled)"));
    assert!(trace.contains("overwritten="));
    for secret in [
        "account-private",
        "root-private",
        "execution-private",
        "private-item",
        "private-remote",
    ] {
        assert!(!trace.contains(secret));
    }
}

#[tokio::test]
async fn dropped_future_and_hash_threshold_keep_terminal_progress() {
    let config = config("account", "root");
    let inbox = ActivityInbox::for_config(&config);
    let work = inbox.observe(async {
        let mut root = execute(&config, "execution");
        root.within(async {
            for size in [128, HASH_PROGRESS_MIN * 2] {
                let mut hash = HashProgress::new(Phase::Checksum, Some(size), Algorithm::Sha256);
                hash.processed((size / 2) as usize);
                hash.processed((size / 2) as usize);
                hash.finish(Outcome::Complete);
            }
            pending::<()>().await;
        })
        .await;
        root.finish(Outcome::Complete);
    });
    {
        let mut work = std::pin::pin!(work);
        assert!(
            std::future::poll_fn(|cx| Poll::Ready(work.as_mut().poll(cx)))
                .await
                .is_pending()
        );
        assert_eq!(inbox.current().len(), 1);
    }
    assert!(inbox.current().is_empty());
    let records = inbox.take_updates();
    let samples: Vec<_> = records
        .iter()
        .filter(|r| r.phase == Phase::Checksum && r.progress.is_some() && r.state == State::Running)
        .collect();
    assert_eq!(samples.len(), 1);
    assert!(
        matches!(samples[0].progress, Some(Progress::Bytes(bytes)) if bytes.hashed == Some(HASH_PROGRESS_MIN))
    );
    let terminal: Vec<_> = records
        .iter()
        .filter(|r| r.phase == Phase::Checksum && r.state == State::Finished(Outcome::Complete))
        .collect();
    assert_eq!(terminal.len(), 2);
    for (sample, processed) in terminal.iter().zip([128, HASH_PROGRESS_MIN * 2]) {
        assert!(
            matches!(sample.progress, Some(Progress::Bytes(bytes)) if bytes.hashed == Some(processed))
        );
    }
    assert_eq!(
        records.last().unwrap().state,
        State::Finished(Outcome::Cancelled)
    );
}

#[tokio::test]
async fn concurrent_updates_remain_monotonic_without_blocking_on_a_consumer() {
    let config = config("account", "root");
    let inbox = ActivityInbox::for_config(&config);
    inbox
        .observe(async {
            let mut execution = execute(&config, "run");
            std::thread::scope(|scope| {
                for _ in 0..8 {
                    let execution = &execution;
                    scope.spawn(move || {
                        for _ in 0..24 {
                            execution.phase(Phase::Dispatch, State::Waiting(Wait::Provider));
                        }
                    });
                }
            });
            execution.finish(Outcome::Complete);
        })
        .await;
    let updates = inbox.take_updates();
    assert!(updates.len() > 1);
    assert!(updates
        .windows(2)
        .all(|window| window[0].sequence < window[1].sequence
            && window[0].updated <= window[1].updated));
    assert_eq!(
        updates.last().unwrap().state,
        State::Finished(Outcome::Complete)
    );
}

#[tokio::test]
async fn blocked_diagnostic_output_drains_terminal_updates_without_holding_the_mailbox_lock() {
    use std::sync::mpsc;

    struct BlockedOutput {
        ready: mpsc::SyncSender<()>,
        release: Option<mpsc::Receiver<()>>,
        bytes: Vec<u8>,
    }

    impl Write for BlockedOutput {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if let Some(release) = self.release.take() {
                self.ready.send(()).unwrap();
                release.recv().unwrap();
            }
            self.bytes.extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    let config = config("account", "root");
    let inbox = ActivityInbox::for_config(&config);
    inbox
        .observe(async {
            let execution = execute(&config, "run");
            let channel = inbox.0.as_ref().unwrap().clone();
            let (ready, entered) = mpsc::sync_channel(0);
            let (release, blocked) = mpsc::sync_channel(0);
            let (published, observed) = mpsc::sync_channel(0);
            let trace = std::thread::scope(|scope| {
                let writer = scope.spawn(move || {
                    let mut output = BlockedOutput {
                        ready,
                        release: Some(blocked),
                        bytes: Vec::new(),
                    };
                    channel.write_pending(&mut output).unwrap();
                    String::from_utf8(output.bytes).unwrap()
                });
                entered.recv_timeout(Duration::from_secs(5)).unwrap();
                let span = &execution;
                let inbox = &inbox;
                scope.spawn(move || {
                    span.phase(Phase::Validate, State::Running);
                    inbox.close();
                    let _ = published.send(());
                });
                let advanced = observed.recv_timeout(Duration::from_secs(5));
                release.send(()).unwrap();
                drop(observed);
                advanced.expect("producer should close before the writer is unblocked");
                writer.join().unwrap()
            });
            assert!(trace.contains("phase=Validate state=Finished(Cancelled)"));
        })
        .await;
    assert!(inbox.take_updates().is_empty());
}

#[tokio::test]
async fn analyzer_correlation_is_distinct_from_the_inventory_parent() {
    let config = config("account", "root");
    let inbox = ActivityInbox::for_config(&config);
    let inventory = crate::inventory::ActivityInbox::new(crate::inventory::ActivityScope {
        account: config.account_id.clone(),
        root: Some(config.sync_root_id.clone()),
    });
    let correlation = CorrelationReference(ActivityReference {
        module: ActivityModule::Analyzer,
        producer: 4,
        session: 4,
        account: config.account_id.clone(),
        root: Some(config.sync_root_id.clone()),
        id: ActivityId(7),
    });
    inbox
        .observe_correlated(Some(correlation.clone()), async {
            let execution = execute(&config, "execution");
            execution
                .within(async {
                    let step = Span::start(Phase::PersistEffect, State::Running);
                    let context = step.activity_context().unwrap();
                    let parent = context.parent.as_ref().unwrap();
                    assert_eq!(parent.module, ActivityModule::Operations);
                    let _lease = inventory
                        .lease(crate::inventory::ActivityOrigin::Operations, Some(&context))
                        .unwrap();
                    let records = inventory.current();
                    assert_eq!(records[0].parent.as_ref(), Some(parent));
                    assert_eq!(records[0].correlation, Some(correlation.clone()));
                })
                .await;
        })
        .await;
    let updates = inbox.take_updates();
    assert!(!updates.is_empty());
    assert!(updates
        .iter()
        .all(|event| event.correlation.as_ref() == Some(&correlation)));
}

/// Drive the real reporting inboxes at deliberate observation boundaries without timing sleeps.
#[tokio::test]
async fn public_actions_follow_receipts_and_explicit_parents_across_modules() {
    use crate::{
        detectors::activity as d,
        inventory::activity as i,
        orchestrator::{consolidation as c, AnalyzerInbox, OrchestratorConfig},
        sync_view as v, StartSynchronizationRequest, SynchronizationItem, SynchronizationState,
    };
    let mut file = crate::orchestrator::analyzer::tests::fixture();
    file.observations.latest_origin = crate::models::ObservationOrigin::Local;
    let config = config(&file.identity.account_id.0, &file.identity.sync_root_id.0);
    let scope = Scope {
        account: config.account_id.clone(),
        root: config.sync_root_id.clone(),
    };
    let coordinator = c::Coordinator::new(&OrchestratorConfig {
        verified_portal_root: false,
        preferences: crate::SynchronizationPreferences {
            confirm_deletions: false,
            ..Default::default()
        },
        provider_id: config.provider_id.clone(),
        sync_root_id: scope.root.clone(),
        roots: StartSynchronizationRequest {
            max_concurrent_operations: std::num::NonZeroUsize::MIN,
            on_demand: false,
            account_id: scope.account.clone(),
            local_root: config.local_root.clone(),
            remote_root_id: config.remote_root_id.clone(),
        },
        expected_root_identity: None,
        trash_propagation_authorized: false,
        initial_association_authorized: false,
    });
    let detectors = d::ActivityInbox::test_scope(scope.clone());
    let inventory = i::ActivityInbox::new(i::Scope {
        account: scope.account.clone(),
        root: Some(scope.root.clone()),
    });
    let operations = ActivityInbox::for_config(&config);
    let analyzer = AnalyzerInbox::new(scope);
    let (mut consolidator, read) = c::Consolidator::new(
        coordinator.clone(),
        detectors.clone(),
        operations.clone(),
        inventory.clone(),
        analyzer.clone(),
    );
    let mut sample = || {
        consolidator.publish(c::Lifecycle::Active, Some(0), SynchronizationState::Running);
        v::project_root(&read.latest(), None)
    };
    assert_eq!(sample().state.convergence, v::Convergence::Unverified);
    let remote = detectors.test_source(d::Source::Remote);
    let scanning = remote.publisher().begin(
        d::Origin::Remote,
        None,
        d::Phase::Collect,
        d::State::Running,
        d::Details {
            progress: [
                Some(d::Progress::new(d::Unit::ItemsCollected, 836, None)),
                Some(d::Progress::new(d::Unit::PagesReceived, 101, None)),
                None,
                None,
                None,
            ],
            ..Default::default()
        },
    );
    let scan = sample().featured.unwrap();
    assert_eq!(scan.kind, v::ActionKind::CheckRemote);
    assert_eq!(scan.current_step().unwrap().kind, v::StepKind::ReadRemote);
    assert_eq!(scan.progress.quantities[1].processed, 101);
    assert_eq!(scan.progress.quantities[0].processed, 836);
    let analysis = analyzer.test_active_analysis(
        &file,
        SynchronizationItem {
            item_id: file.identity.item_id.clone(),
            local_path: file.local.path.clone(),
            display_name: None,
            remote_id: None,
        },
    );
    for (op, phase, kind, name, processed, total) in [
        (
            OperationAction::Download,
            Phase::Download,
            v::ActionKind::Download,
            "report.pdf",
            64,
            100,
        ),
        (
            OperationAction::Upload,
            Phase::Upload,
            v::ActionKind::Upload,
            "video.mp4",
            128,
            256,
        ),
    ] {
        let dispatch = coordinator.begin_with_dispatch(
            c::Phase::Execution,
            None,
            Some(c::Dispatch {
                id: Id("attempt".into()),
                action: op,
                item: SynchronizationItem {
                    item_id: Some(ItemId("item".into())),
                    local_path: None,
                    display_name: Some(name.into()),
                    remote_id: None,
                },
                kind: None,
                outcome: None,
                failure: None,
            }),
        );
        let context = ActivityContext {
            parent: Some(dispatch.identity.clone()),
            correlation: None,
        };
        let id = sample().featured.unwrap().id;
        operations
            .observe_with_context(context, async {
                let mut root = Span::execution(
                    &config,
                    Kind::Execute(op),
                    Some(&Id("attempt".into())),
                    Some(&ItemId("item".into())),
                    Phase::Prepare,
                );
                root.within(async {
                    let mut transfer = Span::start(phase, State::Running);
                    let bytes = Bytes {
                        total: Some(total * 1_000_000),
                        received: (op == OperationAction::Download)
                            .then_some(processed * 1_000_000),
                        submitted: (op == OperationAction::Upload).then_some(processed * 1_000_000),
                        ..Default::default()
                    };
                    transfer.progress(Progress::Bytes(bytes), true);
                    let transferring = sample();
                    assert_eq!(transferring.actions.len(), 3);
                    assert!(transferring
                        .actions
                        .iter()
                        .any(|a| a.kind == v::ActionKind::Analyze
                            && a.analysis_origin == Some(crate::models::ObservationOrigin::Local)));
                    let action = transferring.featured.unwrap();
                    assert_eq!(action.id, id);
                    assert_eq!(action.kind, kind);
                    assert_eq!(
                        action.item.as_ref().unwrap().display_name.as_deref(),
                        Some(name)
                    );
                    assert_eq!(
                        action
                            .current_step()
                            .unwrap()
                            .progress
                            .primary
                            .unwrap()
                            .processed,
                        processed * 1_000_000
                    );
                    assert_eq!(
                        action.current_step().unwrap().progress.coverage,
                        v::Coverage::Determined
                    );
                    transfer.phase(phase, State::Waiting(Wait::Response));
                    assert_eq!(
                        sample().featured.unwrap().state,
                        v::ActivityState::Waiting(v::WaitReason::Response)
                    );
                    transfer.phase(phase, State::Running);
                    assert_eq!(sample().featured.unwrap().id, id);
                    transfer.finish(Outcome::Complete);
                    let mut verify = Span::start(Phase::VerifyContent, State::Running);
                    let verifying = sample().featured.unwrap();
                    assert_eq!(verifying.id, id);
                    assert_eq!(
                        verifying.current_step().unwrap().kind,
                        v::StepKind::VerifyIntegrity
                    );
                    assert!(verifying.last_transfer.is_some());
                    verify.finish(Outcome::Complete);
                    let persist = Span::start(Phase::PersistEffect, State::Running);
                    let mut writing = inventory
                        .write(
                            i::Origin::Operations,
                            i::Persistence::OperationEffect,
                            persist.activity_context().as_ref(),
                        )
                        .unwrap();
                    writing.phase(i::Phase::Commit, i::State::Running);
                    let correlation_only = ActivityContext {
                        parent: None,
                        correlation: Some(CorrelationReference(dispatch.identity.clone())),
                    };
                    let peer = inventory
                        .enumerate(i::Origin::Detectors, Some(&correlation_only))
                        .unwrap();
                    let saving = sample();
                    assert_eq!(saving.actions.len(), 4);
                    assert!(saving
                        .actions
                        .iter()
                        .any(|a| a.related == Some(id) && a.id != id));
                    let action = saving.featured.unwrap();
                    assert_eq!(action.id, id);
                    assert_eq!(action.steps.len(), 4);
                    assert_eq!(action.current_step().unwrap().kind, v::StepKind::Persist);
                    assert_eq!(action.progress.coverage, v::Coverage::Indeterminate);
                    drop(peer);
                    writing.finish(i::State::Complete);
                })
                .await;
                root.finish(Outcome::Complete);
            })
            .await;
        dispatch.finish_dispatch(true, crate::orchestrator::DispatchStatus::Succeeded, None);
        let terminal = sample();
        assert!(terminal
            .recent
            .iter()
            .any(|r| r.id == id && r.outcome == v::Outcome::Confirmed));
        assert_ne!(terminal.state.convergence, v::Convergence::Confirmed);
    }
    drop(analysis);
    drop(scanning);
    let recovery = coordinator.begin(c::Phase::Recovery, None);
    let recover = sample().featured.unwrap();
    assert_eq!(recover.kind, v::ActionKind::Recover);
    assert_eq!(
        recover.current_step().unwrap().kind,
        v::StepKind::CheckPriorEffect
    );
    drop(recovery);
    assert!(sample().actions.is_empty());
}
