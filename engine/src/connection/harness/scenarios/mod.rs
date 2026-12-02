//! Scenario suites. Each test composes a `Scenario`, acts through `Harness`, and verifies results.
mod accounts;
mod bidirectional;
mod conflicts;
mod initial;
mod known_issues;
mod monitoring;
mod recovery;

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
async fn concurrent_trash_scenarios_keep_files_and_metadata_separate() {
    super::run_parallel_isolated_trash_tests(concat!(
        module_path!(),
        "::bidirectional::remote_trash_moves_the_local_file_to_recoverable_trash"
    ))
    .await;
}
