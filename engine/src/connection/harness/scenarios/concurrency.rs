//! Resource/permit acceptance uses held HTTP effects and admitted queued work.
use super::super::*;

#[tokio::test]
async fn independent_effects_share_the_session_limit_suite_regular() {
    for workers in [1, 2, 4] {
        for upload in [false, true] {
            let seed = (0..=workers).fold(Seed::new(), |seed, index| {
                let name = format!("file-{index}.txt");
                if upload {
                    seed.local_file(&name, b"content")
                } else {
                    seed.remote_file(&name, b"content")
                }
            });
            let mut h = Scenario::new("concurrent-effects")
                .concurrency(workers)
                .account("a", seed)
                .prepare()
                .await;
            let gate = Gate::new();
            h.inject(
                "a",
                if upload {
                    Endpoint::UploadChunk
                } else {
                    Endpoint::Download
                },
                Fault::Hold(gate.clone()),
                None,
            );
            h.start("a", Mode::Plain).await;
            let handle = {
                let sessions = h.engine.inner.synchronizations.lock().await;
                sessions
                    .get(&h.acct("a").account.id)
                    .unwrap()
                    .orchestrator
                    .clone()
            };
            h.wait_until("N held effects and bounded queued work", |_| {
                let frame = handle.snapshot();
                gate.arrivals() == workers
                    && frame.queued_commands.is_some_and(|count| count > 0)
                    && frame.work.active_plans == workers
            })
            .await;
            assert_eq!(
                gate.arrivals(),
                workers,
                "N+1 has no permit at the admission boundary"
            );
            assert_ne!(
                h.view("a").unwrap().state.convergence,
                Convergence::Confirmed
            );
            gate.release();
            h.converge("a").await;
            assert_eq!(gate.arrivals(), workers + 1);
            for index in 0..=workers {
                let name = format!("file-{index}.txt");
                assert_eq!(h.local("a").read(&name), b"content");
                assert_eq!(h.remote("a").read(&h.remote_id("a", &name)), b"content");
            }
            h.finish().await;
        }
    }
}

#[tokio::test]
async fn materializations_and_mixed_effects_share_the_limit_suite_extended() {
    for workers in [1, 2, 4] {
        for mixed in [false, true] {
            let seed = (0..=workers).fold(Seed::new(), |seed, index| {
                let name = format!("file-{index}.txt");
                match if mixed { index % 3 } else { 0 } {
                    0 => seed.remote_file(&name, b"content"),
                    1 => seed,
                    _ => seed.local_file(&name, b"before"),
                }
            });
            let h = Scenario::new("concurrent-materializations")
                .concurrency(workers)
                .account("a", seed)
                .launch(Mode::OnDemand)
                .await;
            h.converge("a").await;
            let gate = Gate::new();
            h.inject("a", Endpoint::Download, Fault::Hold(gate.clone()), None);
            h.inject("a", Endpoint::UploadChunk, Fault::Hold(gate.clone()), None);
            let mut requests = tokio::task::JoinSet::new();
            for index in 0..=workers {
                let name = format!("file-{index}.txt");
                match if mixed { index % 3 } else { 0 } {
                    0 => {
                        let row = h
                            .inventory("a")
                            .into_iter()
                            .find(|s| {
                                s.local_path.as_deref()
                                    == Some(std::path::Path::new(&format!("{name}.dsync")))
                            })
                            .unwrap();
                        let engine = h.engine.clone();
                        let account = h.acct("a").account.id.clone();
                        requests.spawn(async move {
                            engine
                                .materialize(account, row.identity.item_id.unwrap())
                                .await
                        });
                    }
                    1 => h.local("a").write(&name, b"content"),
                    _ => h.remote("a").modify(&h.remote_id("a", &name), b"content"),
                }
            }
            let handle = {
                let sessions = h.engine.inner.synchronizations.lock().await;
                sessions
                    .get(&h.acct("a").account.id)
                    .unwrap()
                    .orchestrator
                    .clone()
            };
            handle.request_refresh();
            h.wait_until("N material effects held with bounded queued work", |_| {
                let frame = handle.snapshot();
                gate.arrivals() == workers
                    && frame.queued_commands.is_some_and(|count| count > 0)
                    && frame.work.active_plans == workers
            })
            .await;
            assert_eq!(gate.arrivals(), workers);
            gate.release();
            while let Some(result) = requests.join_next().await {
                result.unwrap().unwrap();
            }
            h.converge("a").await;
            assert_eq!(gate.arrivals(), workers + 1);
            for index in 0..=workers {
                let name = format!("file-{index}.txt");
                assert_eq!(h.local("a").read(&name), b"content");
                assert_eq!(h.remote("a").read(&h.remote_id("a", &name)), b"content");
            }
            h.finish().await;
        }
    }
}

#[tokio::test]
async fn failed_effects_release_slots_and_new_evidence_can_retry_suite_extended() {
    for workers in [1, 2, 4] {
        let seed = (0..workers + 2).fold(Seed::new(), |seed, i| {
            seed.remote_file(&format!("file-{i}.txt"), b"content")
        });
        let mut h = Scenario::new("concurrent-failure-slots")
            .concurrency(workers)
            .account("a", seed)
            .prepare()
            .await;
        let gate = Gate::new();
        h.inject("a", Endpoint::Download, Fault::Truncate(1), Some(1));
        h.inject("a", Endpoint::Download, Fault::Hold(gate.clone()), None);
        h.start("a", Mode::Plain).await;
        let handle = {
            let sessions = h.engine.inner.synchronizations.lock().await;
            sessions
                .get(&h.acct("a").account.id)
                .unwrap()
                .orchestrator
                .clone()
        };
        h.wait_until(
            "failed slot is reused by N independent held effects",
            |_| gate.arrivals() == workers && handle.snapshot().work.operations.unconfirmed > 0,
        )
        .await;
        gate.release();
        h.wait_until("failed item is durably recorded", |h| {
            h.inventory("a").iter().any(|s| {
                s.pending_operations
                    .iter()
                    .any(|p| p.state == crate::inventory::models::OperationState::Failed)
            })
        })
        .await;
        let rows = h.inventory("a");
        for row in rows.into_iter().filter(|s| {
            s.pending_operations
                .iter()
                .any(|p| p.state == crate::inventory::models::OperationState::Failed)
        }) {
            if let Some(id) = row.identity.remote_id {
                h.remote("a").modify(&id.0, b"repaired");
            }
        }
        h.converge("a").await;
        assert!(h.stale_pending("a").is_none());
        h.finish().await;
    }
}

#[tokio::test]
async fn concurrent_applied_effects_recover_after_crash_without_duplicate_creates_suite_extended() {
    for workers in [1, 2, 4] {
        let seed = (0..workers).fold(Seed::new(), |seed, i| {
            seed.local_file(&format!("file-{i}.txt"), b"content")
        });
        let mut h = Scenario::new("concurrent-crash-recovery")
            .concurrency(workers)
            .account("a", seed)
            .prepare()
            .await;
        let gate = Gate::new();
        h.inject(
            "a",
            Endpoint::UploadChunk,
            Fault::HoldAfterApply(gate.clone()),
            Some(workers),
        );
        h.start("a", Mode::Plain).await;
        h.wait_until("N remote creates applied before any response", |_| {
            gate.arrivals() == workers
        })
        .await;
        let identities: Vec<_> = (0..workers)
            .map(|i| h.remote_id("a", &format!("file-{i}.txt")))
            .collect();
        h.crash_engine().await;
        gate.release();
        h.converge("a").await;
        assert_eq!(h.inventory("a").len(), workers);
        for (i, id) in identities.iter().enumerate() {
            let name = format!("file-{i}.txt");
            assert_eq!(&h.remote_id("a", &name), id);
            assert_eq!(h.local("a").read(&name), b"content");
            assert_eq!(h.remote("a").read(id), b"content");
        }
        h.finish().await;
    }
}
