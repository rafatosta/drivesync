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

Inside the manifest SDK (GNOME 50 + Rust extension), never on the host:

```sh
cargo test -p drivesync-engine --lib --offline harness
cargo test -p drivesync-engine --lib --offline harness::scenarios::known_issues -- --ignored   # reproduce findings
```

A passing run is silent. A failing one prints a bounded failure message and the diagnostics directory.
The files retain the scenario script, findings, observed activity, material trees, public views, full Inventory
snapshots, provider mutations, invariant evidence and request lifecycle records.

## Writing a scenario

```rust
#[tokio::test]
async fn local_creation_reaches_the_remote() {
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
  intermediate states. Poll/retry intervals remain the Engine's 15 s. Per-test timing is available with
  `cargo test -- --report-time` on nightly Rust; this Harness does not persist timing summaries. In the current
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
