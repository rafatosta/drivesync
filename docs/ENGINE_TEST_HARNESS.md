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
| Scenarios | `scenarios/` | `initial`, `bidirectional`, `monitoring`, `conflicts`, `recovery`, `accounts`, `known_issues`. |

Reused as is: `Engine::open_with_client` and `with_base_urls`/`with_oauth_base` (test endpoints), the Accounts
OAuth/sign-in flow, `FakeVault` from `accounts::tests` (now `pub(crate)` and shareable across Engine instances so
restarts keep credentials; the only change outside the harness), the Engine's public lifecycle, status
subscription and `sync_view` contracts, and the Inventory SQLite database written by the Engine.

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
failure, injected `Gate`s are released before the diagnostic report is rendered, so provider threads controlled by
the Harness can unwind. Successful `finish` stops workers under a finite shutdown cap before removing scenario data.
These controls bound Harness-owned waits and subprocesses while preserving the scenario directory and provider log
on failure.

`tokio::time::timeout_at` bounds the Harness's asynchronous lifecycle and condition operations. It cannot preempt
a synchronous filesystem or SQLite call already running inside the test process; those calls use local temporary
storage and SQLite's configured busy timeout. The external child-process paths have independent OS-level kill and
reap supervision because cancelling a future cannot stop a process. Interleavings are controlled with `Gate`s and
fault counts, not timing. Debounce and the Engine's schedules are untouched.

`Harness::refresh` calls the Engine's own `request_refresh`, the notification it issues after confirmed effects.
Without it a remote-originated change waits for the provider's 15 s poll. `observe_cycles` waits for provider-visible
monitoring cycles (a changes poll, or a refused request during an outage). `settle` waits until a full cycle changes
neither trees, Inventory nor status.

Convergence (`Harness::converged`) is the conjunction of: equal local and remote trees (content hashes), no
unfinished operation in the Inventory, an idle worker, and the Engine's own published proof. The published proof is
never trusted alone (see F1, F3). `converge_data` waits for the invariants only, for scenarios about the data outcome.

## Invariants (`invariants::check`)

Tree equality with content digests; no duplicate remote paths; no staging leftovers; latest operation of every item
confirmed (superseded failed attempts are history); no unresolved conflict; every remote item maps to exactly one
Inventory item at the same path (and no vanished remote is paired with an existing local file); Inventory local
identity equals the file's inode; Inventory paths stay inside the account root; every paired remote item still exists
(no permanent deletion). `Work` captures provider mutations, transfers, creates and local inodes, to prove that
monitoring produces no work. Scenarios add checks on recoverable trash, kept versions and absence of duplicates.

## Running

Inside the manifest SDK (GNOME 50 + Rust extension), never on the host:

```sh
cargo test -p drivesync-engine --lib --offline harness
cargo test -p drivesync-engine --lib --offline harness::scenarios::known_issues -- --ignored   # reproduce findings
```

A passing run is silent. A failing one prints: scenario script (initial state and actions), engine findings, the
observed activity with timestamps, final local and remote trees, published status and view, Inventory rows with
operation states, provider mutations made by the Engine, violated invariants and the provider request log.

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
* Remote changes rely on `refresh` for speed; the unaided 15 s poll is not exercised by most scenarios.
* Crash simulation drops the Engine without stopping workers; it does not kill a process or tear disk writes.
* Counts of Engine actions come from the public activity view, which coalesces; they are used only for absence checks.
* Passing here does not prove behavior against the real provider or the installed package.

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
repeatedly under CPU load; add a scenario for the unaided 15 s poll.
