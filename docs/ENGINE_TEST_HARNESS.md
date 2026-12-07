# Engine Test Harness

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
never trusted alone (see F1, F3). `converge_data` waits for the invariants only, for scenarios about the data outcome.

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

## Suites and validation

| Suite | Tests | Purpose |
| --- | ---: | --- |
| Regular | 93 | Essential functional and infrastructure regressions |
| Extended | 49 | Broader recovery, monitoring and concurrent scenarios |
| Complete | 142 | Disjoint union of regular and extended |
| Known selections | 1 | Stable selector for the resolved gated F4 regression |
| Python helper tests | 25 | Classification, outcomes and process supervision |

The compiled inventory is authoritative. Every passing Harness test has exactly one
`_suite_regular` or `_suite_extended` suffix. `list` rejects missing classifications, empty suites,
unexpected ignored tests and missing known reproductions. The complete suite includes all passing
Harness tests, including infrastructure tests; it is distinct from `cargo test --workspace`.

Run regular during daily Engine work; use both suites for refactors and public contract changes,
and complete for concurrency, recovery and integration. Before integration, execute all commands in
[Validation](VALIDATION.md), plus:

```sh
python3 -B -m unittest discover -s scripts/tests -p test_engine_harness.py
python3 -B scripts/engine-harness.py list
python3 -B scripts/engine-harness.py regular --threads 8
python3 -B scripts/engine-harness.py extended --threads 8
python3 -B scripts/engine-harness.py complete --threads 1
python3 -B scripts/engine-harness.py complete --threads 8
git diff --check
```

Run all checks inside the same manifest SDK. The helper supervises its native process group with
a finite budget based on scheduling waves, preserves incremental output, terminates descendants on
interruption/deadline and reports forced cleanup as an infrastructure failure. It leaves unrelated
processes alone. It does not change production schedules or global test environment.

When adding a test, choose its suite by behavior and dependencies, retain an essential regular
representative for wider extended cases, and update any isolated-child exact name. Long passing tests
must not be ignored. A new known issue requires an explicit ignored reproduction and an intentional
update to the helper's issue mapping. Verify the inventory and both suites after reclassification.

## Running

Run inside GNOME SDK 50 with the manifest's Rust stable extension, never with host Rust.
From the repository root, a direct SDK shell can be opened with:

```sh
flatpak run --command=sh \
  --filesystem="$PWD" --filesystem="$HOME/.cargo" \
  --env=CARGO_HOME="$HOME/.cargo" org.gnome.Sdk//50
export PATH=/usr/lib/sdk/rust-stable/bin:$PATH
cd /path/to/drivesync
```

The Cargo cache must already contain the locked dependencies. No components are installed or updated.
Inside that shell:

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
cargo test -p drivesync-engine --lib --offline harness::scenarios::known_issues -- --ignored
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

## Failure diagnostics

Failure reporting has one implementation in `report.rs`. A failure writes
`<scenario-directory>/diagnostics/report.txt` and `timeline.json`. The terminal prints the
scenario and directory rather than the complete evidence. Execution identity includes the process and
scenario counter beneath a timestamped process directory, including for parallel scenarios.

The text starts with the original reason, deadline, remaining time, stage and preliminary category.
It then includes the scenario script and initial material hashes/remote identities, findings, the last
400 public observations (with an explicit discarded-observation count), and per-account material,
private staging, public and persisted evidence. Full SHA-256 values are retained. Inventory snapshots
include baseline identities, revisions, conflicts and every operation's state, recovery journal and
applied-effect evidence; historical Failed/Confirmed entries are not treated as unresolved work.
Inventory diagnostics use a read-only SQLite connection with a 100 ms busy timeout. A failed read is
an explicit collection error, never an empty successful Inventory observation.

The global public view and complete account view include the contract's available sessions, revisions,
state dimensions, actions, steps, progress, recent outcomes and audit horizon. These are separate
latest-value observations, not an atomic global/account capture or a lossless subscription history.
No additional asynchronous audit is requested during failure handling.

`timeline.json` contains the script, bounded Harness observation stream, complete provider request
records and provider lifecycle markers. Provider markers share the simulator's existing causal domain:
request entry, processing, socket-write completion/failure and committed remote mutations. A request
held before processing is still visible, including the selected injected fault. A request held after
processing has no response-write event until released. Actual effects are evidenced separately by the
provider mutation journal, remote material and Inventory. A successful socket write is explicitly not
proof of Engine receipt. Query values are omitted; headers, OAuth payloads, credentials and binary
contents are not collected. Event order across independent Harness/provider sources is not inferred
from wall-clock timestamps. Gate arrival/release state is captured before failure cleanup.

Classification is deliberately conservative: invariant violation, timeout, Inventory collection failure
or undetermined cause. Named invariants and collection errors supply more specific associated evidence.
Findings are observations for investigation, not automatic attribution to Engine or F1–F5.
Issue evidence can be compared against actions, status and Inventory;
F2 against descendant records and trash operations; F4 against published pending paths and material;
F5 against request phases, mutations and unconfirmed/recovery records. F4 has a regular gated
regression: old remote evidence is held while the local child is observed, the parent changes on both
replicas, and the child's applied upload is held before its receipt. Obsolete work must already be
retired at that boundary, without waiting for a later queue seal. It runs with limits 1, 2 and 4.
The original uncontrolled loop is retained as extended coverage. Separate gated extended scenarios
also exercise successive renames, a move, atomic replacement, restart and reuse of the old path by
a distinct identity. Pure coordination tests retain real conflicts/uncertain effects and check
invalidation of related transient work independently of the old wait reason.
A separate stopped-session regression covers partial initial downloads, remote reparenting to the
root and wrapper trash while observers are stopped, followed by reopen. It includes graceful
shutdown and interrupted transfers, and requires complete material, Inventory and public convergence.

### Temporal evidence

The invariant audit retains its first violations and re-reads local, remote, private and Inventory
state once. On change it records both samples and retained violations as a finding, and adds
`observation-raced`. It never loops until a favorable sample. The report independently retains its
first samples, performs one boundary re-read and records which sources changed. Stability across
these boundaries is useful evidence, not proof of atomicity or absence of an ABA change. Cross-source
conclusions during change are explicitly inconclusive; earlier violations are not removed.

### Preservation and investigation

Explicit `Harness::fail` persists before releasing gates. `Drop` synchronously performs best-effort
reporting for direct assertions, panics and abandonment without `finish`, before account/provider
resources are destroyed. It installs no global panic hook and starts no asynchronous shutdown.
A per-Harness flag prevents recursive or duplicate reporting. A minimal initialization diagnostic is
written before constructing the simulator/Engine, and removed after successful construction.
A minimal original-reason report is written before fallible collection; the completed report replaces
it using a sibling file and rename. A collection panic or I/O error cannot replace the original
scenario panic. Successful `finish` retains the existing cleanup policy. Unfinished scenarios retain
all original data; files are not copied into a second diagnostic tree.

1. Open the terminal's `diagnostics` directory and read the original failure and stage first.
2. Compare material hashes and remote identities with initial setup and scenario assertions.
3. Match unresolved Inventory operations, recovery paths and effect verification to public actions
   and the published audit horizon. Keep historical operations separate.
4. Follow `started_causal` and request identifiers in `timeline.json`; check fault and barrier state,
   actual mutation evidence and whether any socket response was written.
5. Check `observation-raced` and boundary differences before drawing cross-source conclusions.

### Collection limits

Account collection has a two-second admission budget; later accounts are explicitly skipped once it
expires. This is not preemption of an already running synchronous filesystem/SQLite call. The
existing lifecycle, condition and child-process deadlines remain unchanged. Abort, SIGKILL, exhausted
memory, failure before a writable directory exists and poisoned simulator locks cannot guarantee a
complete report. A direct assertion's original payload remains in test-runner output: `Drop` cannot
recover it without a global hook. Child supervisors write partial reports before spawning and on spawn, exit-status or deadline failures;
a forcibly killed child may only leave the initialization or already written report. A removed/replaced
test executable can still prevent `current_exe()` from being spawned; do not recompile test binaries while
a suite with child scenarios is running. This is an infrastructure failure, not Engine evidence.

There is no universal expected-state or pseudo-random-seed ledger: scenario assertions and explicit
`bytes(seed, length)` calls remain the oracle. Initial files have material hashes, but local edits
outside Harness methods have no invented causal markers. Text evidence is failure-only; initial
hash capture and small provider phase records add bounded work on successful runs. Remote reads do not
produce mutation events; a mutation event requires an actual feed-revision change. Provider history
is retained for the scenario and is not globally bounded; the text limits its request summary to 60
entries while JSON retains the full request evidence. Large Inventory/material trees can still make
files large. These limits are explicit investigation constraints, not approvals of inconclusive runs.

F1's original applied-response barrier is a regular regression. It checks material provider bytes,
nonterminal Inventory work and account/global convergence before releasing the response. Extended
coverage holds update, rename, move and download responses. Functional publications are acknowledged
before material dispatch; progress sampling does not delay this boundary. Routine monitoring remains
independent of material dispatch and does not by itself invalidate a valid proof.

F3's original divergent-content reproduction is a regular regression. Conflict persistence withdraws
confirmation before recording the decision, and command completion publishes durable attention.
Extended coverage checks multiple conflicts, account isolation, restart, explicit resolution and
retirement after equivalent current observations. Historical resolved records do not block proof.

F2's original empty-directory reproduction is regular. Confirmed trash history remains in SQLite,
but does not count as an active descendant when complete current captures still prove that baseline.
Pending/running/unconfirmed effects, unresolved conflicts, restored items and reused paths continue to
block. Execution rechecks Inventory and actual emptiness; provider child queries exclude already
trashed items. Empty-directory identity and current contents remain mandatory; historical directory
timestamps can change when protected children are removed. Extended coverage exercises nested local
and remote trash, multiple descendants, persisted tombstones, restart and a lost directory response.

F5's original lost-upload-start reproduction is regular. An unrecorded initial session can be
continued under its durable reserved ID after source, root, parent and destination revalidation.
A missing/inaccessible provider result remains Unknown; it is not evidence of NotApplied. A new
session is checkpointed before sending bytes, and confirmation still requires marker, identity,
content and stable revision proof. Existing-file content replacements are not resumed blindly.
An unchanged metadata snapshot cannot prove that a timed-out rename, move or trash request will
never apply. Google may resume the same durable intent under its original revision and execution
marker, through the ordinary conditional executor. A failed retry remains uncertain; policy,
source, ancestry and scope checks still apply. Held-before-effect crash cases verify one successful
mutation with N=1, 2 and 4; dropped-request cases verify execution identity reuse, and changed-source
cases require recovery attention without advancing the baseline.
Extended cases cover lost session responses before/after provider processing, empty/multipart files,
restart, changed-source attention, and attribution of completed rename/move/trash effects. Ordinary
interrupted download and provider-outage regressions remain in their existing suites.

## Named regressions and investigations

There are no ignored Harness scenarios in the current inventory. `known F4` is a stable selector
for the gated regular regression; the historical loop is an ordinary extended scenario. Neither
uses `--ignored`. Assertions cover data, identity, durable work and the public convergence proof.

For unresolved selections, the helper preserves native failure statuses and distinguishes a specific
oracle violation (`expected_failure`), an uncontrolled pass (`unexpected_pass`), an inconclusive
failure and infrastructure failure. Timeouts never prove an Engine defect. Resolved selections use
ordinary `passed`/`failed` outcomes; invalid counts, residual processes or collection failures still
fail validation. Native logs and JSON remain the evidence, not the selection label.

Failed scenarios retain their original directories. Direct `flatpak run` has a private `/tmp`;
inspect those paths inside the same SDK. Set an accessible `TMPDIR` before running when evidence
must survive outside that namespace. The runner does not change it. `--output` retains native logs
beside timing/outcome JSON. No behavioral oracle is relaxed to retire a selection.

## Limitations and deferred work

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

Pure tests enumerate 729 independent name/content baseline/replica combinations and all 512 directed
dependency graphs on three nodes, using value and permutation oracles independent of production
comparison and scheduling. The extended reference scenario uses three logical file slots and two
parents, reproducible action seeds, independent expected trees, duplicate refresh requests, observed
provider outages, crash/reopen and limits 1, 2 and 4. Failures are replayed with chunk deletion, bounded
to twelve reduction attempts; the retained witness is not necessarily globally minimal. These
bounded models complement the held-effect scenarios; they do not model every provider behavior.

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

Initial synchronization regressions hold download responses while applying independent local
creations, parent renames, moves into new local ancestors, destination collisions and parent
trash. The obsolete response stays held until reanalysis has progressed; its later release must
not recreate paths, overwrite user content, duplicate remote identities or delete unseen data.
The per-item contract is checked against real Inventory conflicts, unaffected files, folder
aggregation, account isolation and running effects. Queries must not initiate provider requests.


## Native-document scenarios

The `native` scenario group checks scoped reference artifacts against independent
simulator names/identities and a wire-format oracle. NAT-01 covers all five supported
types and genuine HTML in both modes; NAT-02 covers browser URL delegation, multiple
accounts, copies, offline delegation and cold Engine restart. NAT-03/04 exercise
bidirectional location changes, existing conflict choices and recoverable trash.
NAT-05 refuses copied/invalid artifacts and removed representation suffixes. NAT-06
bootstraps a previous-release Inventory association, then checks migration, genuine
HTML preservation, collisions and repeated restart. NAT-08 mixes native metadata and
binary materializations at N=1,2,4 using provider gates. NAT-09 exercises remote
refusal/outage, recovery after session restart and account removal. These use real Engine, Inventory and
filesystem instances, not Analyzer-only mocks.

NAT-07 also runs the Operations regression
`native_migration_crash_windows_recover_the_same_identity_without_remote_effects`:
durable checkpoint barriers interrupt staged publication, trash-receipt persistence,
HTML retirement and effect confirmation. Each restart retains the remote ID and makes
no remote mutation or media/export request. Generic reservation and F1–F5 regressions
remain part of the existing suites. A successful finite suite is not desktop acceptance.
NAT-10 requires the installed Flatpak/Nautilus/portal procedure in
[Desktop integration](DESKTOP_INTEGRATION.md#desktop-acceptance-procedure).
