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

## Architecture

| Part | File | Role |
| --- | --- | --- |
| `DriveSim` / `Remote` | `drive.rs` | Stateful Drive v3 over loopback HTTP: stable ids, parents, duplicate names, versions, strong ETags, change feed, `generateIds`, resumable uploads (v3 and the v2 conditional path), ranged downloads, OAuth token and userinfo. Per-account worlds selected by bearer token. |
| Faults and gates | `drive.rs` | `Status`, `Drop` (before apply), `DropAfterApply` (effect applied, answer lost), `Truncate`, `Delay`, `Hold`/`HoldAfterApply` (a `Gate` that the test releases). Scoped by account, endpoint class and remote item; plus per-account outage. |
| `Local` | `local.rs` | Real files in temporary directories: create, write, atomic save, append, rename, move, permanent removal, and `trash` (freedesktop trash as a file manager does it). |
| `Harness`, `Scenario`, `Seed` | `mod.rs` | Builds Engine instances, signs accounts in through the real OAuth flow, seeds state, starts/stops/restarts/crashes the Engine, waits on conditions. |
| Trace and report | `report.rs` | Records the public status stream and the public activity view; renders the failure report. |
| Invariants | `invariants.rs` | Reusable checks over local tree, remote state and persisted Inventory. |
| Scenarios | `scenarios/` | `initial`, `bidirectional`, `monitoring`, `conflicts`, `recovery`, `accounts`, `public_contract`, `known_issues`. |

Reused as is: `Engine::open_with_client` and `with_base_urls`/`with_oauth_base` (test endpoints), the Accounts
OAuth/sign-in flow, `FakeVault` from `accounts::tests` (now `pub(crate)` and shareable across Engine instances so
restarts keep credentials; the only change outside the harness), the Engine's public lifecycle, status
subscription and `sync_view` contracts, and the Inventory SQLite database written by the Engine.

## Public contract scenarios

`scenarios/public_contract.rs` exercises the consumer-facing `synchronization_view()`,
`subscribe_synchronization_view()`, `account_synchronization_view()`,
`subscribe_account_synchronization_view()` and `synchronization_audit()` APIs against the real Engine. It uses
the public `EngineView`, `AccountView`, `RootView`, state dimensions, `Action`, `Step`, `Progress`, `Quantity`,
`Coverage` and `SynchronizationAudit` types; it does not reproduce projection or aggregation logic.

The suite checks an empty Engine and a configured but unstarted account, then follows account and global
subscriptions from before worker startup through convergence, stop and a new worker session. It checks that the
initial sample is delivered, that the account cursor survives worker replacement, and that the published root,
account and action scopes agree. A fan-out scenario uses two global and two account consumers together, drops an
additional consumer, performs synchronization without external subscribers, then checks the latest value seen by
surviving consumers and a newly created subscription. This tests independent latest-value cursors, not delivery of
every intermediate revision.

The audit scenarios compare captured public counts with local content, DriveSim bytes and persisted Inventory.
During provider outage, the API returns a complete audit of its already captured horizon and the published proof
remains current; after recovery, a fresh complete audit is checked. During a gated applied-but-unconfirmed upload,
the operation is verified in Inventory and in DriveSim, and the API returns an incomplete audit (`initial_complete`
and `coverage_complete` are false); after recovery, a complete audit is checked. Monitoring's
autonomous quiet-poll scenario asserts functional convergence separately from idle/waiting operational state, a
confirmed current audit horizon, unchanged Inventory/material and no material provider mutations. Monitoring requests, operational
activity and file consistency are checked as separate facts.

Controlled upload and download barriers check action ownership (account/root) and in-flight state. The held upload
exposes a transfer stage with submitted bytes and a known matching total; each quantity is checked against its
unit and total, and processed bytes cannot exceed total. The download request barrier occurs before response
headers, while the public transfer span begins only as streamed body chunks arrive. It therefore exposes the
`PrepareTransfer` stage with indeterminate progress at the barrier, not the transfer's received-byte counter. The
Harness currently has no body-chunk barrier, so that metric cannot be deterministically sampled without changing
the simulator. After release, exact downloaded bytes and Inventory are checked. Other quantities are validated
whenever supplied, without inventing values for stages whose contract does not provide a measurement. Action
identity is checked against its account/root and its own steps, while step identity is not required to survive a
stage transition. Process-local action identifiers are not asserted across worker sessions or restarts.

Existing `accounts.rs`, `monitoring.rs`, `recovery.rs`, `conflicts.rs` and `known_issues.rs` scenarios continue to
cover account isolation, autonomous polls, failures, recovery, conflicts and F1–F5 without changing Engine
production behavior. The unconfirmed-effect audit reuses the same applied-response barrier pattern as recovery
scenarios; no known issue reproduction was changed.

These tests respect the API's latest-value semantics: subscriptions begin at the current sample and may coalesce
intermediate publications. Revision values are compared only within the relevant account stream/session, and the
tests do not treat a subscription as an event log. The public audit attests its captured source horizon and effect
epoch; it cannot promise that files remain unchanged after capture. The harness's three-way checks likewise are
not atomic across local files, provider state and Inventory; `check` re-reads to classify races and retains any
violations observed in the initial sample.

The operation-view coverage is intentionally bounded to the upload transfer and download pre-transfer stages. It
does not exhaust all metric producers, unknown totals or retry transitions. Action identity is verified within the observed action
and its scoped steps; persistence across sessions is not part of the public guarantee. F1 remains the known
reproducible case where the public view can report confirmed convergence during an in-flight upload; the ignored
assertion under `known_issues.rs` remains the regression reproduction. These are coverage limits for the stability
audit, not claims that every operation/progress permutation has been proven.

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

### Review findings

Three earlier runs failed `no-staging-leftovers` in `remote_modification_reaches_the_local_file_in_place`,
`bursts_of_remote_events_converge_without_duplicate_transfers` and
`a_provider_outage_defers_work_and_resumes_after_recovery`. The Engine's filesystem replacement path documents
that a `.drivesync-transfer-*` sibling can intentionally retain the previous inode when the trash directory is on
another mount; the execution journal stores its location, and an Engine filesystem test verifies preservation of
both versions. This establishes that the blanket “no such filename at all” rule was too strict. The Harness now
distinguishes that retained version using operation and file evidence, while still failing unowned/abandoned
staging. Confidence is high that this explains the retained files. The earlier failures also captured operation
and convergence state at different moments, so the exact contribution of a transient confirmation race to each
individual report remains indeterminate; the added re-read reports such races rather than suppressing them.
Expected behavior is to allow only a journal-proven retained prior version or an active transfer, and to fail on
an abandoned file after completion. These findings are Harness classification issues; no production Engine code
was changed. F1, F3 and F4 reproductions and assertions remain in `known_issues.rs`.

The cases respectively replace one existing remote file in place; apply 30 remote edits to one file plus 15 new
files; and make one local creation plus one remote edit during a provider outage before recovery. The reviewed
failure reports flagged the staging invariant after their convergence waits. The current reruns pass individually
and as part of parallel and serial scenario-module runs. Exact staging filenames and historical per-run sizes or
operation states were not retained outside those earlier reports, so they cannot be reconstructed retroactively.
New reports include the path, size, identity, checksum, matched operation state and observation timestamp. The
three scenarios now also compare the complete local and remote file sets to explicit expected contents, so shared
loss cannot pass by tree equality alone.

`Work` plus scenario assertions cover idempotence and expected results, while Inventory checks cover account
isolation, identity associations and operation state. Limitations remain: there is no single atomic snapshot across
the three systems; checksums are unavailable for unreadable or non-regular staging entries; and the Harness does
not maintain a universal declarative expected-tree ledger for every scenario. Relevant scenarios must state
their expected contents and identities explicitly.

## Running

Run inside GNOME SDK 50 with the manifest's Rust stable extension, never with host Rust.
From the repository root, a direct SDK shell can be opened with:

```sh
flatpak run --command=sh \
  --filesystem="$PWD" --filesystem="$HOME/.cargo" \
  --env=CARGO_HOME="$HOME/.cargo" org.gnome.Sdk//50
export PATH=/usr/lib/sdk/rust-stable/bin:$PATH
cd /home/tosta/Projetos/drivesync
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
python3 scripts/engine-harness.py known F1
python3 scripts/engine-harness.py known                 # F1–F5, each independently
```

`--threads` controls native libtest concurrency (default eight, one for serial execution).
Scenario selection must match exactly one regular/extended test; full native names also work.
`known F1` through `known F5` select the issue explicitly. The collective known command attempts all
five even if earlier ones fail, and prints each full test name and outcome. It runs the reproductions
one at a time so failure evidence and exit statuses stay attributable.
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
use it for complete validation. Old descriptive substrings still match, but full exact names for the
96 passing tests now end in `_suite_regular` or `_suite_extended`. All isolated-child exact references were
updated with their parent names. Children use `--include-ignored` with their one exact name, allowing
F2's ignored reproduction to run in its isolated trash process without running other ignored tests.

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

## Limitations

* The simulator models Drive semantics the Engine uses today; unsupported requests answer 404/400. It has no
  Workspace types, shortcuts, shared drives, quotas or permission model beyond a per-item read-only flag, and no
  permanent deletion (the Engine's own API for it is disabled).
* New autonomous cases cover remote creation, modification, rename/move, trash, a burst of changes, quiet
  monitoring, recovery after an outage and two independently monitored accounts. These cases prove that the
  running real detector makes `/changes` requests after remote edits, and check expected local content/path,
  identity, Inventory consistency and convergence. Remote trash uses the isolated child process and existing
  recoverable trash policy. Other existing scenarios may still use `refresh()` to focus on their own behavior.
* The autonomous wait treats a successful `/changes` request started after the marked remote mutation and
  observing its expected feed revision as the polling boundary, then awaits the full convergence predicate
  under the shared ten-minute deadline; it does not demand a fixed poll count or
  intermediate states. Poll/retry intervals remain the Engine's 15 s. Native per-test `--report-time` requires nightly Rust; the stable SDK helper can instead
  measure individual native invocations and retain timing JSON with `--output`. In the current
  GNOME 50 SDK run, the 15-test monitoring module took 30.54 s with default parallel execution and 168.62 s with
  `--test-threads=1`. This includes existing refresh-driven scenarios and is not a per-scenario breakdown.
  Provider request logs and failure reports retain request timestamps and statuses.
* The known F4 case remains a probabilistic reproduction. This task's changes add causal markers and barriers
  usable for controlled schedules, but do not alter Engine pending-state behavior. The normal conflict suite now
  holds a response containing the old remote snapshot while a local addition is observed, then renames the remote
  parent before releasing that response; it checks the local and remote contents, item identity and Inventory
  consistency for that explicit interleaving. It does not establish that every stale-pending interleaving has been
  covered. The ignored repeated F4 reproduction remains available, and F4 remains an Engine issue for the
  stability audit.
* In an outage the simulator records failed requests; after restoring availability, the test waits for the next
  autonomous poll and then verifies accumulated remote state. It does not restart the Engine or issue refresh.
  The multi-account scenario checks one unavailable account while the other detects and applies its own edit.
* The scenarios do not claim that a poll alone proves which response contained a change: the expected remote
  item, stable identity, final bytes, Inventory association, material effects and convergence are checked together.
  Intermediate activity views can coalesce. No production Engine behavior was changed.
* Crash simulation drops the Engine without stopping workers; it does not kill a process or tear disk writes.
* Counts of Engine actions come from the public activity view, which coalesces; they are used only for absence checks.
* Passing here does not prove behavior against the real provider or the installed package. The autonomous
  scenarios use real-time provider intervals, so their run time is longer than refresh-driven scenarios.

## Findings in the Engine (not fixed here)

Reproduced by `scenarios/known_issues.rs` (ignored; they fail today) unless noted.

* **F1** Published convergence while work is in flight. With an upload held after the provider applied it
  (Inventory `Upload:Running`, status `Running`), `sync_view` reports `Confirmed`/`Synchronized`.
  `published_convergence_is_withdrawn_while_an_upload_is_in_flight`. The harness also records it as a finding
  whenever it sees it (e.g. during trash and rename scenarios).
* **F2** A synchronized directory whose children were synchronized and then trashed can never be trashed:
  child tombstones count as registered descendants (`trash_tree_safe` false), so the directory stays `Deferred`.
  `emptied_directory_trash_should_converge`; current held-back behavior is asserted in `bidirectional.rs`.
  Related current behavior: a directory trashed with its content at once (file manager behavior) is held back too.
* **F3** An unresolved conflict (different content on each side, Inventory conflict recorded, status `Conflict`) is
  published as `Confirmed`/`Synchronized` with `attention.conflicts == 0`, and a local edit to a read-only remote
  file likewise. `published_convergence_is_withdrawn_during_an_unresolved_conflict`.
* **F4** Stale pending item. A pending entry for a path that vanished (pre-rename `A`, or an editor's temporary
  file) is never cleared, so the convergence proof stays `Pending` although data and Inventory converged. Rare
  race (about 1 in 25 for rename-plus-addition). `a_concurrent_rename_and_addition_leaves_no_stale_pending_item`;
  also seen in the atomic-save scenario.
* **F5** A request lost before the provider applied the upload start leaves the operation `AppliedUnconfirmed`;
  recovery retries every 15 s forever although the provider has no trace of the item.
  `a_lost_upload_start_should_recover_and_converge`; safe current behavior asserted in `recovery.rs`.

Behavior verified as safe: conflicts keep both versions (same-file edits, delete versus edit in both directions,
name collisions, differently moved directories); duplicate remote names are not projected and are reported
(`NameCollision`); permanent local deletion is never propagated (`TrashRefused`); remote trash and local trash stay
recoverable; lost responses, crashes and restarts neither duplicate nor corrupt.

## Recommendations for the stability audit

Fix F1/F3 at the audit/view layer (the proof must account for in-flight operations, recorded conflicts and
unsynchronized differences); define clearing of pending entries for vanished paths (F4); decide whether tombstoned
children block folder trash (F2) and how an unprovable lost upload start is resolved (F5); run the scenarios
repeatedly under CPU load. Autonomous poll scenarios now cover the unaided 15 s monitoring path.

## Failure diagnostics (item 7)

`report.rs` remains the single reporting implementation. A failure writes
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
Findings are observations for investigation, not automatic attribution to Engine or F1–F5. The known
issue reproductions remain unchanged: F1/F3 can be compared against actions, status and Inventory;
F2 against descendant records and trash operations; F4 against published pending paths and material;
F5 against request phases, mutations and unconfirmed/recovery records. F4 is still probabilistic.

### Temporal evidence

The invariant audit retains its first violations and re-reads local, remote, private and Inventory
state once. On change it records both samples and retained violations as a finding, and adds
`observation-raced`. It never loops until a favorable sample. The report independently retains its
first samples, performs one boundary re-read and records which sources changed. Stability across
these boundaries is useful evidence, not proof of atomicity or absence of an ABA change. Cross-source
conclusions during change are explicitly inconclusive; earlier violations are not removed.
The item 5 caveat is therefore exposed with evidence, rather than resolved by artificial atomicity.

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

For example, `diagnostic-assertion` records a direct assertion while the Rust test runner retains the
original assertion message. `diagnostic-barrier` records `[(0, false)]` before release. The
`diagnostic-unconfirmed` fixture observes a processed upload at a response barrier and verifies its
Inventory operation and provider fault markers. Diagnostic fixtures catch controlled failures so
regular tests pass; they remove their own artifacts after inspection.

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
`bytes(seed, length)` calls remain the oracle. Initial files now have material hashes, but local edits
outside Harness methods have no invented causal markers. Text evidence is failure-only; initial
hash capture and small provider phase records add bounded work on successful runs. Remote reads do not
produce mutation events; a mutation event requires an actual feed-revision change. Provider history
is retained for the scenario and is not globally bounded; the text limits its request summary to 60
entries while JSON retains the full request evidence. Large Inventory/material trees can still make
files large. These limits are explicit investigation constraints, not approvals of inconclusive runs.

### Item 7 validation

GNOME SDK 50 with its Rust extension: formatting, workspace/all-target Clippy with warnings denied,
workspace tests, private-item rustdoc, doctests and whitespace checks passed. The final Harness run
passed 96 tests with five unchanged known-issue reproductions ignored, both serially (262.53 s) and
with eight test threads (47.49 s). This includes invariants, isolation, deadlines, concurrency and
public-contract coverage. Eleven reporting fixtures passed in five parallel repetitions, each taking
0.24–0.25 s; the deterministic temporal boundary fixture also passed. The existing ignored F1 and F3
assertions were run separately and failed as expected, producing complete retained reports and causal
JSON. No F1–F5 assertion or production implementation was changed.

These are suite durations, not an isolated overhead benchmark against the parent commit. The change
adds initial hashes, small provider phase records and failure-only rendering; it adds no Engine polling
or retry delay. The first overlapping build/serial validation exposed the replaced-executable child
spawn limitation described above; the final validation ran without concurrent recompilation and passed.

## Execution suites (item 8)

Previously the default `harness` substring selected all 96 passing tests together, plus five ignored
reproductions. Themes did not express execution cost: the monitoring module contains both short
refresh-driven checks and real 15-second autonomous polls, and `known_issues` contains a passing
safe-behavior regression as well as failing desired-behavior reproductions.

Classification now lives in each native test name, with the suffix `_suite_regular` or `_suite_extended`.
The five ignored F1–F5 names and assertions are unchanged. There is no manual classification manifest,
feature gate, external framework or module relocation. `list` derives the inventory from the compiled
executable and independently lists ignored tests. It rejects unclassified tests, extra/missing ignored
reproductions and empty suites. Complete selects the disjoint union once in a single libtest invocation;
child invocations belong to their parent scenario, not additional inventory entries. In particular,
`concurrent_trash_scenarios_keep_files_and_metadata_separate_suite_extended` intentionally invokes
the regular remote-trash test twice in independent child processes to compare isolation of identical
filenames and metadata. Complete also selects the regular parent once. This existing fixture reuse is
intentional execution inside a distinct guarantee, not duplicate top-level suite selection. The 96 passing
tests map one-to-one to their previous names after stripping the suffix. No passing test became ignored.

Regular is the minimum daily regression base: all initial and bidirectional operations, content and
identity preservation, recoverable deletion and refusal, initial association, ordinary conflicts,
idempotence, independent accounts, public lifecycle/subscriptions/audit and held upload/download
progress. All internal invariant, deadline, isolation and reporting fixtures remain regular.
Recovery keeps failed/truncated downloads, failed uploads and the bounded slow-provider case in regular,
so basic failure recovery is checked before extended runs. A short barrier does not by itself make a
test extended: public progress and diagnostic evidence are essential regular guarantees.

Extended adds unaided provider polls and multi-cycle quiet observation, burst coalescing, controlled old
snapshots and directory interleavings, outage/account interaction, applied-but-unconfirmed recovery,
crash/restart recovery, persistent failing-item independence, and public subscription fan-out/outage/
unconfirmed audits. The concurrent trash supervisor is extended because it launches multiple complete
isolated Engine scenarios; ordinary trash subprocesses and the short kill/reap fixture stay regular.
Several extended cases are quick: their classification reflects deeper combinations and dependencies,
not a blanket duration threshold. Both suites support parallel or serial execution, share exactly the
same Harness, deadlines, reports and isolation, and require neither real accounts nor external internet.
Polling intervals, assertions, invariants and production Engine behavior are unchanged.

| Theme | Regular | Extended | Known |
| --- | ---: | ---: | ---: |
| Invariants | 7 | 0 | 0 |
| Failure reports | 11 | 0 | 0 |
| Scenario infrastructure | 5 | 1 | 0 |
| Initial | 6 | 0 | 0 |
| Bidirectional | 14 | 0 | 0 |
| Conflicts | 8 | 4 | 0 |
| Monitoring | 6 | 10 | 0 |
| Recovery | 4 | 7 | 0 |
| Accounts | 2 | 2 | 0 |
| Public contract | 5 | 3 | 0 |
| Known-issue module | 1 | 0 | 5 |
| **Total** | **69** | **27** | **5** |

`cargo test --workspace` continues to run every regular and extended test, ignoring F1–F5 as before.
Regular-only execution is an explicit convenience; it does not redefine workspace acceptance.
Before integration, run complete plus the repository's formatting, all-target Clippy, workspace tests,
private-item documentation, doctests and `git diff --check`. Also run the classification checker and its
Python classification/outcome unit tests (`python3 -B -m unittest discover -s scripts/tests -p test_engine_harness.py`).
No merge, remote push or PR is part of this item.

Inside the same SDK shell, the complete pre-integration procedure is:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --offline -- -D warnings
python3 -B -m unittest discover -s scripts/tests -p test_engine_harness.py
python3 scripts/engine-harness.py list
python3 scripts/engine-harness.py complete --threads 8
cargo test --workspace --offline
cargo doc --workspace --offline --no-deps --document-private-items
cargo test --workspace --offline --doc
git diff --check
```

Run `complete --threads 1` when verifying serial behavior. Known reproductions are a separate
investigation step; their failure is never an accepted substitute for any command above.

| Development situation | Recommended suite |
| --- | --- |
| Daily Engine change | Regular |
| Internal module refactor | Regular and extended |
| Concurrency or recovery change | Complete |
| Public contract change | Regular and extended |
| Known defect investigation | Individual reproduction and related tests |
| Before integrating a branch | Complete |

### Known reproduction outcomes

The helper always preserves non-success for known-issue investigation, including an unexpected pass;
expected failures are not converted to successful validation. It records the native exit status and:

* `expected_failure`: only the specific published-convergence inequality oracle (F1/F3), or F4's explicit
  stale-path finding, with no timeout/deadline/infrastructure marker in the captured output. This is
  narrowly recognized reproduction evidence; inspect the retained report and timeline before attribution.
* `unexpected_pass`: native test passed; investigate rather than declaring the issue fixed. In particular,
  F4 repeats an uncontrolled interleaving up to 80 times: a pass means the defect was not observed.
* `inconclusive`: a completed failing test without the specific evidence above. F2 and F5 currently wait
  for convergence and can time out; that timeout alone never counts as successful reproduction. Inspect
  tombstones/deferred directory operations for F2 and provider phases/unconfirmed recovery for F5.
* `infrastructure_failure`: abnormal native process termination, invalid native completion/count, or
  classification/build/selection failure. A recognized spawn failure or collection failure also requires
  infrastructure investigation rather than defect attribution.

Generic panics and timeout failures are conservative, inconclusive evidence even if the defect is known.
Classification of a failure is limited to available output; generic test setup panics cannot always be
separated automatically from functional failures. The existing reports remain authoritative evidence,
including collection errors and temporally incompatible observations. Known runs do not delete failed
scenario directories. With direct `flatpak run`, the SDK has its own `/tmp`; inspect those paths
inside the same SDK environment. For a caller-selected persistent temporary location, export `TMPDIR`
to an accessible directory before starting the suite; the helper itself never changes it. Use `--output` to retain native output beside timing/outcome JSON. No F1–F5 oracle
is relaxed or corrected here.

### Adding or reclassifying tests

Choose the suite after reading the behavior and dependencies, not the theme. Give every new passing
Harness test exactly one suffix. Keep an essential representative in regular when adding a broader
extended variant. Do not mark a long test ignored. A genuine new known defect requires an ignored
reproduction with an explicit issue identifier and an intentional update to the small identifier-to-test
mapping in the helper. Run `list` to check the compiled inventory, both suites, and complete. When changing
a test used by `run_isolated_trash_test` or the parallel supervisor, update its exact string reference too.
Use individual measurements to justify changes; no time budget or instability exemption is implied.

### Classified native inventory and individual measurements

Measured on 2026-12-03 in GNOME SDK 50, Rust/Cargo 1.98.1, x86_64, 12 available logical
CPUs, local temporary filesystem, debug test profile and offline dependency cache. No deliberate CPU
load was applied; this is a preliminary reference, not item 9 load acceptance. Each test below ran in
one separate native invocation with one thread; elapsed monotonic durations include process startup,
Harness setup, shutdown and any owned child, but exclude compilation. Initial build/check took 9.680 s.
The individual run preceded the final snake_case suffix spelling; only names were subsequently
changed, and the table maps those same tests to their final names. All 96 passed; the individual durations sum to 261.719 s (regular 14.459 s; extended 247.260 s).
These sums are not substitutes for the single-process serial/parallel suite measurements below.

#### Regular (69)

Names below omit only `connection::harness::`; use the full prefix for native `--exact`.

| Native test | Individual seconds |
| --- | ---: |
| `invariants::tests::active_transfer_stage_is_distinguished_from_an_abandoned_stage_suite_regular` | 0.002 |
| `invariants::tests::confirmed_replacement_retention_requires_matching_prior_content_and_stage_checkpoint_suite_regular` | 0.002 |
| `invariants::tests::earlier_unresolved_operation_is_not_hidden_by_a_later_confirmation_suite_regular` | 0.003 |
| `invariants::tests::equal_material_trees_with_a_missing_expected_file_are_rejected_suite_regular` | 0.002 |
| `invariants::tests::failed_history_is_terminal_when_a_later_operation_is_confirmed_suite_regular` | 0.002 |
| `invariants::tests::non_update_operation_cannot_own_a_retained_replacement_suite_regular` | 0.003 |
| `invariants::tests::temporal_recollection_detects_change_and_preserves_first_violation_suite_regular` | 0.229 |
| `report::tests::active_barrier_is_recorded_before_cleanup_suite_regular` | 0.007 |
| `report::tests::applied_unconfirmed_effect_and_fault_are_reported_suite_regular` | 0.219 |
| `report::tests::classification_does_not_infer_known_engine_defects_suite_regular` | 0.002 |
| `report::tests::collection_failure_preserves_original_reason_suite_regular` | 0.004 |
| `report::tests::direct_assertion_preserves_artifacts_and_original_panic_suite_regular` | 0.004 |
| `report::tests::expired_condition_produces_timeout_evidence_suite_regular` | 0.085 |
| `report::tests::invariant_report_contains_real_material_difference_suite_regular` | 0.234 |
| `report::tests::parallel_reports_are_isolated_and_success_is_cleaned_suite_regular` | 0.004 |
| `report::tests::provider_headers_payloads_and_query_values_are_not_artifacts_suite_regular` | 0.008 |
| `report::tests::remote_read_observations_are_not_reported_as_mutations_suite_regular` | 0.006 |
| `report::tests::supervisor_partial_report_exists_without_a_child_engine_suite_regular` | 0.004 |
| `scenarios::accounts::independent_accounts_synchronize_simultaneously_in_isolation_suite_regular` | 0.247 |
| `scenarios::accounts::stopping_one_account_leaves_the_other_running_suite_regular` | 0.490 |
| `scenarios::bidirectional::local_creation_reaches_the_remote_suite_regular` | 0.277 |
| `scenarios::bidirectional::local_deletion_trashes_the_remote_item_recoverably_suite_regular` | 0.310 |
| `scenarios::bidirectional::local_modification_reaches_the_remote_as_the_same_item_suite_regular` | 0.284 |
| `scenarios::bidirectional::local_move_preserves_remote_identity_suite_regular` | 0.264 |
| `scenarios::bidirectional::local_rename_preserves_remote_identity_suite_regular` | 0.249 |
| `scenarios::bidirectional::permanent_local_deletion_is_never_propagated_suite_regular` | 0.220 |
| `scenarios::bidirectional::remote_creation_reaches_the_local_tree_suite_regular` | 0.276 |
| `scenarios::bidirectional::remote_modification_reaches_the_local_file_in_place_suite_regular` | 0.252 |
| `scenarios::bidirectional::remote_move_preserves_local_identity_suite_regular` | 0.275 |
| `scenarios::bidirectional::remote_rename_preserves_local_identity_suite_regular` | 0.254 |
| `scenarios::bidirectional::remote_trash_moves_the_local_file_to_recoverable_trash_suite_regular` | 0.310 |
| `scenarios::bidirectional::simultaneous_changes_to_independent_files_all_propagate_suite_regular` | 0.412 |
| `scenarios::bidirectional::trashing_a_whole_directory_at_once_is_held_back_without_loss_suite_regular` | 0.462 |
| `scenarios::bidirectional::trashing_an_empty_directory_propagates_suite_regular` | 0.311 |
| `scenarios::child_supervisor_kills_and_reaps_a_stuck_process_suite_regular` | 0.106 |
| `scenarios::conflicts::a_duplicate_created_after_convergence_leaves_the_original_untouched_suite_regular` | 0.249 |
| `scenarios::conflicts::a_local_edit_of_a_read_only_remote_file_is_kept_and_not_uploaded_suite_regular` | 0.258 |
| `scenarios::conflicts::duplicate_remote_names_are_not_projected_locally_and_are_reported_suite_regular` | 0.061 |
| `scenarios::conflicts::local_modification_versus_remote_trash_keeps_the_local_edit_suite_regular` | 0.273 |
| `scenarios::conflicts::local_trash_versus_remote_modification_keeps_the_remote_edit_suite_regular` | 0.310 |
| `scenarios::conflicts::name_collision_at_initial_synchronization_keeps_both_suite_regular` | 0.050 |
| `scenarios::conflicts::name_collision_between_new_items_keeps_both_after_convergence_suite_regular` | 0.259 |
| `scenarios::conflicts::same_file_modified_on_both_sides_keeps_both_versions_suite_regular` | 0.273 |
| `scenarios::initial::disjoint_files_on_both_sides_are_merged_suite_regular` | 0.218 |
| `scenarios::initial::empty_local_and_remote_converge_without_any_effect_suite_regular` | 0.226 |
| `scenarios::initial::equivalent_files_on_both_sides_are_associated_only_when_authorized_suite_regular` | 0.216 |
| `scenarios::initial::local_only_files_of_every_size_are_uploaded_suite_regular` | 0.458 |
| `scenarios::initial::nested_directories_are_created_in_both_directions_suite_regular` | 0.434 |
| `scenarios::initial::remote_only_files_of_every_size_are_downloaded_suite_regular` | 0.278 |
| `scenarios::isolated_child_check_rejects_zero_tests_suite_regular` | 0.002 |
| `scenarios::known_issues::emptied_directory_trash_is_held_back_by_child_tombstones_suite_regular` | 0.465 |
| `scenarios::later_wait_cannot_extend_an_expired_scenario_deadline_suite_regular` | 0.066 |
| `scenarios::monitoring::a_change_after_convergence_is_detected_and_converges_again_suite_regular` | 0.271 |
| `scenarios::monitoring::an_editor_style_atomic_save_updates_the_same_remote_item_suite_regular` | 0.235 |
| `scenarios::monitoring::appending_to_a_file_is_detected_as_a_modification_suite_regular` | 0.259 |
| `scenarios::monitoring::converged_state_stays_quiet_across_monitoring_cycles_suite_regular` | 0.247 |
| `scenarios::monitoring::downloads_do_not_trigger_uploads_or_further_remote_writes_suite_regular` | 0.248 |
| `scenarios::monitoring::uploads_do_not_trigger_downloads_or_rewrites_suite_regular` | 0.250 |
| `scenarios::public_contract::empty_and_configured_unstarted_engine_publish_inactive_roster_suite_regular` | 0.008 |
| `scenarios::public_contract::public_audit_agrees_with_material_and_inventory_after_convergence_suite_regular` | 0.238 |
| `scenarios::public_contract::public_operation_view_scopes_a_held_download_and_confirms_received_bytes_suite_regular` | 0.439 |
| `scenarios::public_contract::public_operation_view_scopes_a_held_upload_and_exposes_stage_progress_suite_regular` | 0.432 |
| `scenarios::public_contract::public_subscriptions_follow_start_convergence_stop_and_restart_suite_regular` | 0.441 |
| `scenarios::recovery::a_failed_download_leaves_no_partial_file_and_is_retried_suite_regular` | 0.234 |
| `scenarios::recovery::a_failed_upload_is_retried_without_duplicating_the_remote_item_suite_regular` | 0.228 |
| `scenarios::recovery::a_slow_provider_delays_but_never_corrupts_suite_regular` | 0.628 |
| `scenarios::recovery::a_truncated_download_is_never_published_suite_regular` | 0.237 |
| `scenarios::scenario_condition_wait_is_bounded_by_global_deadline_suite_regular` | 0.045 |
| `scenarios::scenario_deadlines_are_independent_suite_regular` | 0.104 |
#### Extended (27)

Names below omit only `connection::harness::`; use the full prefix for native `--exact`.

| Native test | Individual seconds |
| --- | ---: |
| `scenarios::accounts::a_provider_fault_in_one_account_leaves_the_other_untouched_suite_extended` | 0.456 |
| `scenarios::accounts::an_outage_of_one_account_does_not_hold_back_the_other_suite_extended` | 0.648 |
| `scenarios::concurrent_trash_scenarios_keep_files_and_metadata_separate_suite_extended` | 0.311 |
| `scenarios::conflicts::a_directory_moved_to_different_parents_on_each_side_is_held_back_suite_extended` | 0.278 |
| `scenarios::conflicts::held_old_remote_snapshot_interleaves_with_local_addition_and_remote_rename_suite_extended` | 15.164 |
| `scenarios::conflicts::local_directory_rename_and_remote_addition_inside_merge_suite_extended` | 0.309 |
| `scenarios::conflicts::remote_directory_rename_and_local_addition_inside_merge_suite_extended` | 0.281 |
| `scenarios::monitoring::bursts_of_local_events_are_debounced_into_few_effects_suite_extended` | 0.669 |
| `scenarios::monitoring::bursts_of_remote_events_converge_without_duplicate_transfers_suite_extended` | 0.414 |
| `scenarios::monitoring::changes_request_started_before_remote_edit_does_not_satisfy_autonomous_wait_suite_extended` | 15.063 |
| `scenarios::monitoring::converged_state_stays_quiet_across_autonomous_provider_polls_suite_extended` | 30.045 |
| `scenarios::monitoring::remote_change_burst_converges_to_the_explicit_final_state_autonomously_suite_extended` | 15.150 |
| `scenarios::monitoring::remote_change_during_outage_is_found_after_autonomous_recovery_suite_extended` | 30.220 |
| `scenarios::monitoring::remote_creation_and_modification_are_detected_without_refresh_suite_extended` | 30.102 |
| `scenarios::monitoring::remote_rename_and_move_preserve_local_identity_without_content_transfer_suite_extended` | 15.110 |
| `scenarios::monitoring::remote_trash_is_detected_autonomously_and_keeps_a_recovery_copy_suite_extended` | 15.132 |
| `scenarios::monitoring::simultaneous_accounts_monitor_remotely_and_recover_independently_suite_extended` | 30.251 |
| `scenarios::public_contract::public_audit_rejects_an_unconfirmed_effect_then_confirms_recovered_operation_suite_extended` | 30.236 |
| `scenarios::public_contract::public_audit_reports_provider_outage_and_recovers_after_availability_returns_suite_extended` | 0.219 |
| `scenarios::public_contract::public_latest_value_subscriptions_are_independent_and_survive_unobserved_work_suite_extended` | 0.250 |
| `scenarios::recovery::a_crash_during_a_download_never_leaves_a_corrupt_file_suite_extended` | 0.263 |
| `scenarios::recovery::a_crash_during_an_upload_resumes_without_duplicates_suite_extended` | 0.309 |
| `scenarios::recovery::a_failing_item_does_not_block_independent_items_and_recovers_when_the_fault_clears_suite_extended` | 0.222 |
| `scenarios::recovery::a_lost_upload_response_is_reconciled_without_duplicates_suite_extended` | 0.223 |
| `scenarios::recovery::a_lost_upload_start_is_held_for_recovery_and_never_replayed_suite_extended` | 0.237 |
| `scenarios::recovery::a_provider_outage_defers_work_and_resumes_after_recovery_suite_extended` | 15.428 |
| `scenarios::recovery::restart_after_an_unconfirmed_effect_recovers_without_replay_suite_extended` | 0.270 |

#### Known issues (5; unchanged ignored names)

| Identifier | Native test after `connection::harness::scenarios::known_issues::` |
| --- | --- |
| F1 | `published_convergence_is_withdrawn_while_an_upload_is_in_flight` |
| F2 | `emptied_directory_trash_should_converge` |
| F3 | `published_convergence_is_withdrawn_during_an_unresolved_conflict` |
| F4 | `a_concurrent_rename_and_addition_leaves_no_stale_pending_item` |
| F5 | `a_lost_upload_start_should_recover_and_converge` |

### Suite measurements and validation

Single native invocation per suite, final suffix spelling, same environment as the individual run.
All six runs passed with no ignored or omitted tests inside the selected suite. Durations below are
execution only; cached Cargo build/check time is listed separately and is not included in them.

| Suite | Tests | Serial, 1 thread (s) | Parallel, 8 threads (s) | Build/check before serial / parallel (s) |
| --- | ---: | ---: | ---: | ---: |
| Regular | 69 | 14.204 | 2.320 | 0.091 / 0.139 |
| Extended | 27 | 247.728 | 45.636 | 0.090 / 0.092 |
| Complete | 96 | 262.011 | 47.388 | 0.185 / 0.099 |

The longest individual cases were simultaneous autonomous accounts (30.251 s), the recovered
unconfirmed public audit (30.236 s), autonomous outage recovery (30.220 s), autonomous creation plus
modification (30.102 s), and two quiet autonomous polls (30.045 s). The next group took about 15 s:
provider outage recovery, held old snapshot, autonomous remote burst/trash/rename and the causal poll
boundary. All belong to extended. The slowest regular individual was the explicitly delayed provider
(0.628 s), followed by stopping one account independently (0.490 s). This supports the separation
without removing fundamental coverage or changing real schedules. Several fast extended cases remain
there because of their deeper recovery/interleaving combinations.

These are single preliminary observations, not statistical performance guarantees. Debug builds,
local disk/cache, scheduling and filesystem behavior affect results. No deliberate load repetitions or
isolated diagnostic-overhead benchmark were performed. The table cannot establish real Drive or
installed Flatpak integration; all remote behavior is DriveSim on loopback.

Final mandatory checks ran exclusively in GNOME SDK 50 with its Rust extension: `cargo fmt --all --check`,
workspace/all-target Clippy with `-D warnings`, compiled listing/classification, both suites and complete
with one/eight threads, individual scenario selection, rejected missing/ambiguous selections,
`cargo test --workspace`, private-item workspace rustdoc and workspace doctests passed. The 15 Python
classification/outcome checks passed as well. `git diff --check` passed. Workspace results were 63 app
unit tests passed (29 previously ignored), 564 Engine unit tests passed (32 ignored, including F1–F5),
one Accounts integration test, 307 provider integration tests and one doctest passed. This preserves
all 96 Harness passing tests; the extra 15 Python checks do not change the Rust Harness count.

The collective known run selected each ignored test exactly once and returned native failure status
101. F1 (0.231 s) and F3 (0.255 s) violated the published-convergence oracle; F4 (0.321 s) reported a
stale pending path in round zero. F2 (90.303 s) and F5 (90.018 s) failed convergence waits and were
classified inconclusive, never successful reproductions by timeout alone. No unexpected pass occurred
in that run; F4 remains probabilistic. Full text and parseable structured timelines were verified for
all five, including the full child report/timeline behind F2's supervisor partial report. The explicit
F1 command independently selected one test and returned 101 with `expected_failure` (0.245 s).
No known-issue assertion or production behavior was changed.

Files changed are limited to `engine/src/connection/harness/{invariants,report}.rs`, its eight thematic
scenario modules and `scenarios/mod.rs` (names/exact references), `harness/mod.rs` (allow the one exact
ignored child reproduction), this document, `scripts/engine-harness.py` and
`scripts/tests/test_engine_harness.py`. The five reproductions retain their original names, ignored
reasons and assertions. Removing suffixes and ignoring whitespace yields identical scenario,
invariant and report code to `df25105`. Inventory realness, DriveSim, account temporary roots, causal
markers/gates, timeouts, cleanup, temporal observation evidence and failure preservation are reused.

The remaining individual identifier commands also selected exactly one reproduction each: F2 returned
101/inconclusive (90.324 s), F3 101/expected_failure (0.250 s), F4 101/expected_failure (3.055 s),
and F5 101/inconclusive (90.026 s). Together with individual F1, all five identifier selectors were
exercised independently as well as collectively. The workspace output was separately counted to
confirm exactly 96 Harness passes and five Harness ignored reproductions. The final helper's 15
Python checks were rerun after its last edit and passed. Execution logs and measurement JSON are local
validation artifacts under `_build/item8-*`, not additional tracked reports or a classification manifest.
