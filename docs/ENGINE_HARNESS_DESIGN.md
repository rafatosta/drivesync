# Engine Harness design

Read this when changing Harness infrastructure, isolation or convergence assertions. For commands and scenario authoring, see the [Harness guide](ENGINE_TEST_HARNESS.md). For retained failure evidence, see [diagnostics](ENGINE_HARNESS_DIAGNOSTICS.md).

## Architecture and responsibilities

The Harness composes the real Engine through private Connection test seams. DriveSim is a stateful
Google Drive v3 provider over loopback HTTP, with account-scoped identities, revisions, strong ETags,
change feeds, conditional writes, resumable uploads and ranged downloads. OAuth and credentials are
simulated; the local filesystem and SQLite Inventory are real. The simulator supplies observations
and executes requests; synchronization decisions remain in the Engine.

Fault injection is scoped by account, endpoint and optionally remote item. It can reject requests,
drop them before effects, lose responses after effects, truncate downloads, delay responses or hold
them at explicit gates. Causal markers distinguish request admission, committed mutations and the
revision observed by a successful changes request. Wall-clock timestamps alone do not establish order.

Scenarios cover initial synchronization, bidirectional changes, autonomous monitoring, content
conflicts, automatic remote-name collision suffixes (including on-demand projections), recovery,
multiple accounts and the public Engine contract. The duplicate-name scenarios check that every
remote identity keeps its ID and content while projected local paths converge. Infrastructure
regressions validate the Harness itself. Rustdoc and executable scenarios define helper contracts
and exact assertions.

Public contract tests exercise global/account views, subscriptions, lifecycle replacement, scoped
actions, transfer progress and captured audits. Subscriptions retain the latest value and may coalesce
intermediate publications. A private `#[cfg(test)]` Session seam joins source observers before
controlled audit captures while leaving the auditor running; restarting recreates the observers.
Source coverage and operation confirmation are separate facts: complete coverage can coexist with
unconfirmed effects, and does not imply an initially complete audit.

## Isolation

* Each scenario creates a unique temporary directory under `$TMPDIR/drivesync-harness-<pid>-<nanos>/`; account data,
  local roots, Inventory, simulated OAuth configuration and trace state are scoped beneath that scenario directory.
  Passing scenarios remove their directory; failures retain it for the report and diagnosis.
* Scenarios that exercise filesystem trash run in a dedicated child test process. The parent passes explicit,
  scenario-unique `XDG_DATA_HOME` and `HOME` values to that child before it starts. The process executing the rest of
  the workspace tests never changes either variable. The child uses the real Engine trash operation and real
  freedesktop `Trash/files` and `Trash/info` directories; no trash behavior is mocked.
* The child trash fixture is removed after a successful scenario and preserved after failure. Independent child
  processes have independent trash roots, including when identical filenames are trashed concurrently.
* No keyring: the vault is in memory. No external host: the Google client points at the loopback simulator.
* The writer lease is a host-wide exclusion by provider subject, so every scenario uses a unique subject.
* The Inventory is read through a read-only SQLite connection, because the production open path prepares the schema
  with a write transaction and would contend with the Engine.

### Filesystem acceptance

`DRIVESYNC_HARNESS_LOCAL_ROOT` places scenario-unique local roots under an explicitly
provided writable directory while keeping Inventory, OAuth fixtures and reports in the
normal temporary directory. Successful roots are removed; failed roots are preserved.
Use a fresh isolated directory, grant it to the production app with `flatpak document-export
-r -w -d -a com.rtosta.DriveSync PATH`, and pass its sandbox-visible `/run/flatpak/doc/...`
path when executing the compiled Harness binary inside that app. Do not add direct access
to the underlying native directory, which would bypass the filesystem under test.

Run `filesystem_initial_modes_publish_and_reopen_safely`, `remote_only_files_of_every_size`, `nat01_all_native_types_and_real_html`,
`on_demand_materialization_coalesces`, `on_demand_interrupted_materialization`, and
`independent_effects_share_the_session_limit` both natively in the manifest SDK and
inside the production sandbox with the portal root. These exercise downloads, empty
files, native references, placeholders, materialization, recovery and concurrency.
The filesystem unit tests also inject unsupported anonymous-file creation and distinguish
it from permission, capacity, read-only and I/O failures that must remain failures.

The opt-in real-account test `real_on_demand_materialization_and_runtime_policy`
also accepts `DRIVESYNC_REAL_INITIAL_MODE=traditional` (default: `on-demand`).
It verifies the authorized test account before creating isolated fixtures and moves
its remote fixture to trash after success. Supply a fresh local child directory and
isolated account metadata for each filesystem/mode; retain the production application
identity for Secret Service access. This does not authorize using unrelated accounts.

## Deterministic execution

No arbitrary sleeps. Waits (`Harness::wait_until`) wake on provider activity, published status/view changes, and a
100 ms heartbeat that exists only because the filesystem offers no subscription; correctness never depends on it.
Each scenario receives a monotonic ten-minute deadline when `Scenario::new` is called, before Engine setup,
account preparation and worker startup. Ten minutes allows up to forty 15 s provider recovery/poll intervals
plus setup and observation work, while bounding a stuck CI scenario. A deliberately long scenario can opt in with
`Scenario::new("name").with_timeout(Duration::from_secs(...))`; this keeps the same start point and only changes
that scenario's limit. The deadline is shared across setup, every subsequent wait, restart and finish; it is never
renewed by an operation. Each condition wait still has its existing 90 s cap, further shortened to the scenario's
remaining time. Reports distinguish an individual wait timeout from global expiry and include elapsed time and
the most recently recorded Harness stage.

Trash child processes are polled with `try_wait`; the supervisor kills and reaps a child at its deadline. Parallel
children are polled together and all are killed/reaped if one fails or the group deadline expires. On scenario
failure, barrier state and diagnostics are persisted before injected `Gate`s are released, so provider threads controlled by
the Harness can unwind without erasing the original barrier evidence. Successful `finish` stops workers under a finite shutdown cap before removing scenario data.
These controls bound Harness-owned waits and subprocesses while preserving the scenario directory and provider log
on failure.

`tokio::time::timeout_at` bounds the Harness's asynchronous lifecycle and condition operations. It cannot preempt
a synchronous filesystem or SQLite call already running inside the test process; those calls use local temporary
storage and SQLite's configured busy timeout. The external child-process paths have independent OS-level kill and
reap supervision because cancelling a future cannot stop a process. Interleavings are controlled with `Gate`s and
fault counts, not timing. Debounce and the Engine's schedules are untouched.

`Gate::held` reports when a matching request has reached a barrier; `arrivals` and `is_released` expose its
arrival count and release state. `Hold` stops a request before provider effects, while `HoldAfterApply` stops
its response after effects. Active gates are tracked separately from one-shot fault rules, so `clear_faults`
releases even a gate whose rule has already been consumed; gate waits remain bounded by the scenario's global
deadline.

`DriveSim` assigns a monotonically increasing causal marker under its state lock when a remote mutation is
committed and when a provider request enters the simulator. Each completed request retains its start marker;
successful `/changes` requests also retain the feed revision read while serving the request. Autonomous
convergence requires a successful request from the same account whose start marker follows the mutation and
whose observed revision includes the expected change. Millisecond timestamps remain in the log for diagnosis,
but do not establish causal order. Failed provider requests are counted separately from healthy monitoring
cycles, which require successful `/changes` responses.

`Harness::refresh` calls the Engine's own `request_refresh`, the notification it issues after confirmed effects.
Without it a remote-originated change waits for the provider's real 15 s poll. Existing scenarios may use
`converge`, `converge_data`, `settle` and `observe_cycles` when they validate other behavior; `observe_cycles`
requests refreshes and is not evidence of autonomous monitoring. The dedicated monitoring cases use
`converge_autonomously` and `observe_autonomous_cycles`, which only wait for provider-visible `/changes` requests
and never notify the Engine. Provider outage recovery also retries on the Engine's unchanged 15 s schedule.

Convergence (`Harness::converged`) is the conjunction of: equal local and remote trees (content hashes), no
unfinished operation in the Inventory, an idle worker, and the Engine's own published proof. The published proof is
never trusted alone (see [F1 and F3 diagnostics](ENGINE_HARNESS_DIAGNOSTICS.md#named-regressions-and-investigations)). `converge_data` waits for the invariants only, for scenarios about the data outcome.

## Invariants (`invariants::check`)

`check` is a final-state audit and reads independent evidence from the real local tree, the simulated remote and a
read-only Inventory snapshot. It checks content-tree equality (including SHA-256), duplicate remote paths,
remote-to-Inventory identity and path correspondence, local baseline identity, safe account-relative paths,
unresolved conflicts, nonterminal operations and that previously paired remote items have not disappeared.
Scenario assertions remain the independent oracle for known expected outcomes (specific contents, preserved IDs,
trashed versions and expected creations); tree equality by itself cannot prove that both sides have not lost the
same expected file. The harness does not implement a second Analyzer or infer expected scenario results from the
Engine's own published state.

An item has unfinished work when *any* recorded `Pending`, `Running` or `AppliedUnconfirmed` operation remains.
A later confirmation does not hide an earlier unresolved effect. Terminal `Failed` and `Confirmed` history is
allowed; failed work is not required to disappear from the journal. For staging artifacts, an exact recovery
journal path tied to a nonterminal operation is classified as an active transfer. A retained previous version is
accepted only for a confirmed, verified `UpdateLocalContent` operation with a persisted stage-identity checkpoint
and matching prior identity, size and SHA-256 bytes. An unowned artifact, or one without this proof, violates
`no-staging-leftovers`. Artifacts record relative path, kind, size, local identity, checksum and observation time;
operation IDs/states are included in the finding. Private entries are walked below nested user directories, while
the internal `.drivesync` database directory is not traversed.

The audit separately evaluates material equality, persisted Inventory state and the Engine's published convergence
proof (`Harness::converged`), as well as whether the worker is idle. `converge_data` intentionally tests material
and Inventory outcomes without requiring the published proof. `Work` captures provider mutations, transfers,
creates and local inodes for post-convergence idempotence checks; it does not count normal monitoring reads as
work. Public activity/status subscriptions may coalesce intermediate states, so they are evidence for absence
checks and diagnostics, not a complete operation history.

Local and remote trees, Inventory and private files cannot be snapshotted atomically. `check` records the start
time, reads them, performs the comparisons, then reads them again and records the finish time. If any snapshot
changed, it reports `observation-raced` and which views changed; violations from the first observation are
retained. This detects instability without claiming global atomicity. A later clean observation therefore cannot
erase a violation already recorded.
