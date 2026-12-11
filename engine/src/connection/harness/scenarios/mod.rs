//! Scenario suites. Each test composes a `Scenario`, acts through `Harness`, and verifies results.
mod accounts;
mod bidirectional;
mod concurrency;
mod conflicts;
mod initial;
mod known_issues;
mod latency;
mod monitoring;
mod native;
mod on_demand;
mod public_contract;
mod recovery;
mod reference;

/// Deterministic pseudo-random content, distinct per `seed`, so a mix-up of files is detectable.
pub(super) fn bytes(seed: u8, len: usize) -> Vec<u8> {
    let mut state = 0x9e37_79b9_7f4a_7c15u64 ^ u64::from(seed);
    (0..len)
        .map(|_| {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 33) as u8
        })
        .collect()
}

/// Two independent Engine processes trash the same relative filename concurrently.
#[tokio::test]
async fn concurrent_trash_scenarios_keep_files_and_metadata_separate_suite_extended() {
    super::run_parallel_isolated_trash_tests(concat!(
        module_path!(),
        "::bidirectional::remote_trash_moves_the_local_file_to_recoverable_trash_suite_regular"
    ))
    .await;
}

#[tokio::test]
async fn scenario_condition_wait_is_bounded_by_global_deadline_suite_regular() {
    let h = super::Scenario::new("deadline-never-condition")
        .prepare()
        .await;
    // Advance the existing deadline only after real filesystem initialization completes.
    tokio::time::pause();
    tokio::time::advance(
        h.remaining()
            .saturating_sub(std::time::Duration::from_millis(40)),
    )
    .await;
    let error = h
        .try_wait("condition that never becomes true", &mut |_| false)
        .await;
    assert!(error.unwrap_err().contains("global scenario deadline"));
}

#[tokio::test]
async fn later_wait_cannot_extend_an_expired_scenario_deadline_suite_regular() {
    let h = super::Scenario::new("deadline-sequential-waits")
        .prepare()
        .await;
    tokio::time::pause();
    tokio::time::advance(h.remaining() + std::time::Duration::from_millis(10)).await;
    let error = h
        .try_wait("second wait after the shared limit", &mut |_| true)
        .await;
    assert!(error.unwrap_err().contains("global scenario deadline"));
}

#[tokio::test(start_paused = true)]
async fn scenario_deadlines_are_independent_suite_regular() {
    let short =
        super::Scenario::new("deadline-short").with_timeout(std::time::Duration::from_millis(80));
    let long =
        super::Scenario::new("deadline-long").with_timeout(std::time::Duration::from_millis(400));
    tokio::time::advance(std::time::Duration::from_millis(100)).await;
    assert!(short.deadline <= tokio::time::Instant::now());
    assert!(long.deadline > tokio::time::Instant::now());
}

#[tokio::test]
async fn child_supervisor_kills_and_reaps_a_stuck_process_suite_regular() {
    let mut child = std::process::Command::new("sh")
        .args(["-c", "sleep 30"])
        .spawn()
        .expect("test child starts");
    let result = super::supervise_child(
        &mut child,
        tokio::time::Instant::now() + std::time::Duration::from_millis(80),
    )
    .await;
    assert!(result.unwrap_err().contains("was killed"));
    assert!(child.try_wait().unwrap().is_some());
}

#[test]
fn isolated_child_check_rejects_zero_tests_suite_regular() {
    assert!(std::panic::catch_unwind(|| {
        super::assert_child_ran_test("running 0 tests\ntest result: ok. 0 passed", "missing")
    })
    .is_err());
}

#[tokio::test]
async fn locked_inventory_is_unavailable_until_a_real_snapshot_can_be_read_suite_regular() {
    use sha2::{Digest, Sha256};
    let h = super::Scenario::new("inventory-observation-lock")
        .account("a", super::Seed::new())
        .launch(super::Mode::Plain)
        .await;
    h.converge("a").await;
    h.stop("a").await;
    let path = h.engine.inner.synchronization_directory.join(format!(
        "{:x}.sqlite3",
        Sha256::digest(h.acct("a").account.id.0.as_bytes())
    ));
    let writer =
        rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)
            .unwrap();
    writer.execute_batch("BEGIN EXCLUSIVE").unwrap();
    assert!(h.observe_inventory("a").is_err());
    assert!(
        !h.data_converged("a"),
        "a failed read must not look like an empty converged Inventory"
    );
    assert!(h
        .violations("a")
        .iter()
        .any(|v| v.invariant == "inventory-observation-unavailable"));
    let mut attempts = 0;
    h.try_wait("Inventory becomes observable", &mut |h| {
        attempts += 1;
        let ready = h.data_converged("a");
        if attempts == 1 {
            assert!(!ready);
            writer.execute_batch("ROLLBACK").unwrap();
        }
        ready
    })
    .await
    .unwrap();
    assert!(attempts >= 2);
    assert!(h.violations("a").is_empty());
    assert!(h
        .trace
        .findings()
        .iter()
        .any(|finding| finding.contains("Inventory observation unavailable")));
    h.finish().await;
}

mod preferences;
