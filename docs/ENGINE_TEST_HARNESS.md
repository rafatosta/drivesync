# Engine Test Harness

Read only what the task needs: this guide covers running and authoring scenarios; [design](ENGINE_HARNESS_DESIGN.md) covers isolation, deterministic execution and invariants; [diagnostics](ENGINE_HARNESS_DIAGNOSTICS.md) covers failure evidence and named regressions.

## Purpose and scope

The harness runs the real Engine in controlled, isolated and reproducible integration scenarios. It composes the
real Accounts, Google client, Detectors, Analyzer, Orchestrator, Operations and Inventory. Only the outside world is
simulated. It does not replace any Engine module and does not implement synchronization decisions.

It needs no GUI, GNOME extension, real account, credential or network. It is compiled for tests only
(`engine/src/connection/harness/`, `#[cfg(test)]`) and adds no production code or dependency. It lives under
`connection` so it reaches the same private composition seams as `connection/tests.rs` (`open_with_client`,
`sources_enabled`) without widening production visibility.

Unlike unit tests (one module, mocked neighbours, e.g. `MockOperator`), the scripted-reply HTTP servers of the
provider contract tests (one request, one canned answer), and the `live_*` tests (real Drive, ignored), the harness
drives complete synchronization over a stateful remote and the real filesystem.

## Suites and validation

Regular covers essential regressions; extended adds broader recovery, monitoring and concurrency coverage. Complete is their disjoint union. Counts are intentionally not duplicated here: use `python3 -B scripts/engine-harness.py list` for the current compiled inventory. Python helper tests validate classification and process supervision separately.

The compiled inventory is authoritative. Every passing Harness test has exactly one
`_suite_regular` or `_suite_extended` suffix. `list` rejects missing classifications, empty suites,
unexpected ignored tests and missing known reproductions. The complete suite includes all passing
Harness tests, including infrastructure tests; it is distinct from `cargo test --workspace`.

Choose checks by impact using [Validation](VALIDATION.md#check-selection). Complete already includes regular and extended; do not run all three for the same unchanged revision. The helper supervises its process group under a finite budget, retains incremental output and reports forced cleanup as infrastructure failure. It leaves unrelated processes alone.

When adding a test, choose its suite by behavior and dependencies, retain an essential regular
representative for wider extended cases, and update any isolated-child exact name. Long passing tests
must not be ignored. A new known issue requires an explicit ignored reproduction and an intentional
update to the helper's issue mapping. Verify the inventory and complete suite after reclassification.

## Running

Environment and common commands are defined in [Validation](VALIDATION.md#commands).

These are alternative selections inside the manifest SDK shell; choose using the validation table:

```sh
python3 scripts/engine-harness.py list
python3 scripts/engine-harness.py regular --threads 8
python3 scripts/engine-harness.py extended --threads 8
python3 scripts/engine-harness.py complete --threads 8
python3 scripts/engine-harness.py complete --threads 1
python3 scripts/engine-harness.py scenario local_creation_reaches_the_remote_suite_regular
python3 scripts/engine-harness.py known F4
python3 scripts/engine-harness.py known                 # named regressions/investigations, each independently
```

`--threads` controls native libtest concurrency (default eight, one for serial execution).
This is independent of `StartSynchronizationRequest.max_concurrent_operations`, the positive
per-session effect limit. The application internally selects four for new and restored scopes;
this is not persisted. Harness scenarios use
`Scenario::concurrency(1|2|4)` to exercise the same production pipeline with different limits;
held provider effects and queued work establish the bound, rather than counts of spawned tasks.
Scenario selection must match exactly one regular/extended test; full native names also work.
`known F4` selects the deterministic regular regression. Resolved selections run without
`--ignored` and preserve ordinary success/failure statuses. The collective known command attempts
every named selection independently; unresolved selections retain the conservative investigation
classification. Selection does not skip the ordinary regular/extended suite inventory checks.
`--output _build/results.json` retains execution times, statuses and adjacent native output logs.
`--measure-individual` runs selected tests in separate native invocations to obtain preliminary
individual durations; it is optional measurement, not the normal execution path.

The helper compiles once with Cargo's JSON artifact discovery, then uses that executable's native
`--list`, `--ignored`, `--exact` and `--test-threads` options. It does not schedule scenarios, change
process-global test environment, or rebuild while child processes are running. Do not start a separate
build against the same target directory until it exits. Build/check time is recorded separately from
execution time. Native failure exit codes propagate; an invalid inventory, ambiguous selection or
zero-test result fails explicitly. No external testing framework or dependency is introduced.

Native alternatives remain available:

```sh
cargo test -p drivesync-engine --lib --offline -- _suite_regular --test-threads=8
cargo test -p drivesync-engine --lib --offline -- _suite_extended --test-threads=8
cargo test -p drivesync-engine --lib --offline harness -- --test-threads=8
```

The helper additionally checks classification integrity and the number of tests actually executed;
use it for complete validation. Full exact names for
passing tests end in `_suite_regular` or `_suite_extended`. Children use `--include-ignored` with their one exact name, allowing
an exact isolated trash scenario to run without selecting other ignored tests.

A passing run is silent. A failing one prints a bounded failure message and the diagnostics directory.
The files retain the scenario script, findings, observed activity, material trees, public views, full Inventory
snapshots, provider mutations, invariant evidence and request lifecycle records.

## Writing a scenario

```rust
#[tokio::test]
async fn local_creation_reaches_the_remote_suite_regular() {
    let h = Scenario::new("example")
        .account("a", Seed::new().remote_file("base.txt", b"base"))
        .launch(Mode::Plain)            // or InitialAssociation / TrashPropagation
        .await;
    h.converge("a").await;               // wait + verify invariants
    h.local("a").write("dir/new.txt", b"created locally");
    h.converge("a").await;
    assert_eq!(h.remote("a").read(&h.remote_id("a", "dir/new.txt")), b"created locally");
    h.finish().await;                    // stops workers, removes temporary data
}
```

Use `prepare()` plus `start()` to inject faults before work begins, `inject`/`Gate` for interleavings,
`restart_engine`/`crash_engine` for recovery, and several `.account(..)` calls for multi-account scenarios.

## Coverage and limitations

- DriveSim models only the Drive semantics currently used by these scenarios. It does not cover
  full Google Workspace content/export semantics, shortcuts, shared drives, quotas or a full permission model. Native reference metadata is covered by the NAT scenarios; unsupported
  requests fail explicitly. Permanent provider deletion is not implemented.
- Autonomous scenarios observe successful changes requests causally following remote mutations and
  then check material state, identity, Inventory and convergence. Refresh-driven cases do not prove
  autonomous polling. Real Engine poll/retry intervals remain unchanged.
- Local trees, remote state and Inventory are sequential observations, not a globally atomic snapshot.
  Recollection detects changes and retains initial violations. SQLite unavailability never counts as
  an empty converged Inventory; condition checks remain pending and retain the read error.
- Crash scenarios drop/reopen the Engine; they do not kill a process or simulate torn disk writes.
  Public activity is coalesced and cannot provide a complete operation history. Progress coverage is
  bounded to the stages asserted by executable scenarios.
- Synchronous filesystem/SQLite work cannot be preempted by an asynchronous timeout. Report admission
  budgets and process supervision bound different operations; neither guarantees a report after
  SIGKILL, abort, resource exhaustion or failure before writable initialization.
- Controlled offline tests do not establish real-provider, installed Flatpak, portal, accessibility or
  manual GUI acceptance. See [Validation](VALIDATION.md).
- `scripts/engine-harness-validation.py` retains optional bounded repeated/load campaign support.
  Finite scenarios and descriptive cost measurements do not establish unbounded fairness or
  production throughput under arbitrary host/provider load.

Pure reconciliation and scheduler tests complement integrated scenarios with independent value and permutation oracles. Exact enumerations and scenario assertions belong in executable tests, not a duplicated coverage inventory.

The ignored manual fixture `connection::benchmarks::reconciliation_cost` runs outside the Harness
suite inventory. Run it alone with `--ignored --nocapture --test-threads=1`; the environment variables
`DRIVESYNC_BENCH_FILES`, `DRIVESYNC_BENCH_WORKERS`, `DRIVESYNC_BENCH_ACCOUNTS` (default one)
and `DRIVESYNC_BENCH_REMOTE=1` select the input. Use fresh processes for each repetition
with one, two and five accounts and limits one and four; account count is a fixture input,
not an application cap.
It measures initial reconciliation, subtree rename, incremental edit, provider reconnection,
reopen and explicit concurrent materialization against the real Engine and isolated worlds.
JSON records contain elapsed time, process CPU,
process lifetime peak RSS, provider requests, Inventory queries and Rust allocation requests/bytes.
Rust counters exclude C allocations; requested bytes are not retained heap size. SQLite counters
begin after connection initialization, and intervals include account background work. Use identical
instrumentation/builds and fresh processes when comparing revisions; host load and repetitions
must be reported with the results.

## Native documents and initial synchronization

For exact coverage and assertions, consult the [scenario sources](../engine/src/connection/harness/scenarios) and compiled inventory. Native-document scenarios exercise scoped artifacts, activation, metadata reconciliation, refusal, recovery and concurrent binary work. Initial-sync and item-health scenarios verify stale-response safety and passive queries independently of Engine publications.

Controlled scenarios do not establish installed desktop acceptance. Use the [file activation procedure](FILE_ACTIVATION.md#desktop-acceptance-procedure) for Flatpak, Nautilus, MIME and browser-portal behavior.
