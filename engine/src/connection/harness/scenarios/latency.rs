//! End-to-end demand timing against the real Engine and simulated HTTP provider.
use super::super::*;
use std::time::{Duration, Instant};

#[tokio::test]
async fn demand_open_latency_matrix_suite_extended() {
    for size in [4096, 1024 * 1024, 16 * 1024 * 1024] {
        for (workers, background_download) in
            [(0, false), (1, false), (4, false), (1, true), (4, true)]
        {
            let payload = super::bytes(17, size);
            let mut seed = Seed::new().remote_file("target.bin", &payload);
            if background_download {
                for i in 0..12 {
                    seed = seed.local_file(&format!("background-{i:02}.bin"), b"before");
                }
            }
            let h = Scenario::new("demand-open-latency")
                .concurrency(workers.max(1))
                .account("a", seed)
                .launch(Mode::OnDemand)
                .await;
            h.converge("a").await;
            let target_id = h.remote_id("a", "target.bin");
            let download = Gate::new();
            h.inject_for(
                "a",
                Endpoint::Download,
                &target_id,
                Fault::Hold(download.clone()),
                Some(1),
            );
            let endpoint = if background_download {
                Endpoint::Download
            } else {
                Endpoint::UploadChunk
            };
            let before_count = h.requests("a", endpoint);
            let busy = Gate::new();
            if workers > 0 {
                h.inject("a", endpoint, Fault::Hold(busy.clone()), Some(workers));
                h.inject(
                    "a",
                    endpoint,
                    Fault::Delay(Duration::from_millis(100)),
                    None,
                );
                for i in 0..12 {
                    let name = format!("background-{i:02}.bin");
                    if background_download {
                        h.remote("a").modify(&h.remote_id("a", &name), b"after");
                    } else {
                        h.local("a").write(&name, b"background");
                    }
                }
                h.wait_until("all background slots occupied", |_| {
                    busy.arrivals() == workers
                })
                .await;
            }
            let engine = h.engine.clone();
            let descriptor = h.local("a").path("target.bin.dsync");
            let wall_start = crate::orchestrator::timestamp().unix_millis;
            let simulator_start = h.sim.elapsed_ms();
            let started = Instant::now();
            let request = tokio::spawn(async move { engine.materialize_path(descriptor).await });
            // A controlled occupied-slot interval, common to baseline and candidate.
            if workers > 0 {
                tokio::time::sleep(Duration::from_millis(100)).await;
                busy.release();
            }
            h.wait_gate(&download).await;
            let durable = h
                .inventory("a")
                .iter()
                .flat_map(|row| &row.pending_operations)
                .find(|op| op.action == crate::models::OperationAction::Materialize)
                .map(|op| op.created_at.unix_millis - wall_start)
                .expect("durable intent precedes HTTP dispatch");
            let http = download.first_arrival().unwrap().duration_since(started);
            let released = started.elapsed();
            let completed_background = h.requests("a", endpoint) - before_count;
            download.release();
            // Bound publication sampling error to one heartbeat plus executor delay.
            tokio::time::timeout(h.remaining(), async {
                while !h.local("a").exists("target.bin") {
                    tokio::time::sleep(Duration::from_millis(2)).await;
                }
            })
            .await
            .unwrap();
            let published = started.elapsed();
            let path = tokio::time::timeout(Duration::from_secs(30), request)
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            let confirmed = started.elapsed();
            // Simulate the desktop consumer actually opening and reading the returned path.
            assert_eq!(std::fs::read(path).unwrap(), payload);
            let opened = started.elapsed();
            let transfer = h
                .sim
                .log()
                .into_iter()
                .find(|entry| {
                    entry.endpoint == Endpoint::Download
                        && entry.file_id.as_deref() == Some(&target_id)
                })
                .unwrap();
            let socket_written = h
                .sim
                .diagnostics()
                .into_iter()
                .find(|entry| {
                    entry["request"].as_u64() == Some(transfer.started_causal)
                        && entry["phase"].as_str()
                            == Some("response written to socket; Engine receipt unproven")
                })
                .unwrap()["at_ms"]
                .as_u64()
                .unwrap() as f64
                - simulator_start as f64;
            eprintln!(
                "DEMAND_LATENCY {}",
                serde_json::json!({
                    "bytes": size, "workers": workers, "durable_ms": durable,
                    "http_ms": http.as_secs_f64()*1000.0, "gate_release_ms": released.as_secs_f64()*1000.0, "published_ms": published.as_secs_f64()*1000.0,
                    "socket_written_ms": socket_written, "confirmed_ms": confirmed.as_secs_f64()*1000.0, "opened_ms": opened.as_secs_f64()*1000.0,
                    "completed_background_before_download": completed_background,
                    "background": if background_download { "download" } else { "upload" }
                })
            );
            h.converge("a").await;
            h.finish().await;
        }
    }
}

#[tokio::test]
async fn demand_priority_preserves_regular_progress_suite_regular() {
    let seed = (0..6).fold(Seed::new(), |seed, i| {
        seed.remote_file(&format!("target-{i}.bin"), b"demand")
    });
    let h = Scenario::new("demand-fairness")
        .concurrency(1)
        .account("a", seed)
        .launch(Mode::OnDemand)
        .await;
    h.converge("a").await;
    let occupied = Gate::new();
    h.inject(
        "a",
        Endpoint::UploadChunk,
        Fault::Hold(occupied.clone()),
        Some(1),
    );
    let regular = Gate::new();
    h.inject(
        "a",
        Endpoint::UploadChunk,
        Fault::Hold(regular.clone()),
        None,
    );
    for i in 0..8 {
        h.local("a")
            .write(&format!("background-{i}.bin"), b"background");
    }
    h.wait_gate(&occupied).await;
    let downloads = Gate::new();
    h.inject(
        "a",
        Endpoint::Download,
        Fault::Hold(downloads.clone()),
        None,
    );
    let mut requests = tokio::task::JoinSet::new();
    for i in 0..6 {
        let engine = h.engine.clone();
        let path = h.local("a").path(&format!("target-{i}.bin.dsync"));
        requests.spawn(async move { engine.materialize_path(path).await });
    }
    let handle = {
        let sessions = h.engine.inner.synchronizations.lock().await;
        sessions
            .get(&h.acct("a").account.id)
            .unwrap()
            .orchestrator
            .clone()
    };
    h.wait_until("demand plans admitted with occupied slot", |_| {
        handle.snapshot().work.queued_plans >= 10
    })
    .await;
    occupied.release();
    h.wait_gate(&downloads).await;
    assert_eq!(
        regular.arrivals(),
        0,
        "demand overtakes independent queued sync"
    );
    downloads.release();
    h.wait_gate(&regular).await;
    assert!(
        h.requests("a", Endpoint::Download) <= 3,
        "regular work progresses before a fourth demanded plan"
    );
    regular.release();
    while let Some(result) = requests.join_next().await {
        assert_eq!(std::fs::read(result.unwrap().unwrap()).unwrap(), b"demand");
    }
    h.converge("a").await;
    assert_eq!(h.requests("a", Endpoint::Download), 6);
    assert_eq!(h.requests("a", Endpoint::UploadChunk), 8);
    h.finish().await;
}
