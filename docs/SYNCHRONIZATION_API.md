# Public synchronization views

Applications can read the Engine-wide view before any worker starts. Each known account has its own view and can own one configured root. A root publishes concurrent actions, the currently selected stage of each action, independent measurements, outstanding work, recent outcomes and the evidence behind its convergence state. The public Rust types live in `drivesync_engine::sync_view`.

## Reading and following state

| Method on `Engine` | Result |
| --- | --- |
| `synchronization_view()` | Latest shared `Arc<EngineView>`, including the local account roster |
| `account_synchronization_view(&id)` | Latest shared `Arc<AccountView>` for a known account |
| `subscribe_synchronization_view()` | Independent `ViewSubscription<EngineView>` for all accounts and roster changes |
| `subscribe_account_synchronization_view(&id)` | Independent `ViewSubscription<AccountView>` for a known account, across worker restarts |
| `synchronization_audit(id).await` | Explicit functional check of a captured horizon. Its evidence also reaches the shared views |

An unknown or removed account returns `None` from the account accessors. Read `current()` after subscribing, then await `changed()`. Each read acknowledges that subscriber's observed revision. Removal closes the account channel after its last value. A global subscriber observes the account disappear and can discover a later addition. Dropping the Engine closes its channels. Dropping a cursor leaves synchronization running.

```rust
let mut updates = engine.subscribe_synchronization_view();
let mut view = updates.current();
loop {
    render_summary(&view.state, view.active_accounts);
    if let Some(action) = &view.featured {
        render_action(action.kind.key(), action.item.as_ref());
        if let Some(step) = action.current_step() {
            render_stage(step.kind.key(), step.state, &step.progress);
        }
    }
    render_attention(&view.state.attention);
    let Some(next) = updates.changed().await else { break };
    view = next;
}
```

The rendering functions above belong to the application. The module's rustdoc includes a compiling account-subscription example. Both subscriptions work on a GLib executor. No consumer timer, Tokio runtime or graphical selection is required.

## Ownership, identity and publication

Detectors, Analyzer, Operations and Inventory continue to report their own work. The Orchestrator records dispatch purpose, receipt decisions, blockers and capture evidence in its immutable root snapshots. The connection keeps the accepted root snapshot for each bound session. A single projection per published root revision feeds the account and global watch channels. Account and global readers share action objects through `Arc`. The legacy `SynchronizationStatus`, `SynchronizationMonitor`, subscription, `work` and `pending` APIs continue to serve the existing application from the original producers.

`ActivityKey` identifies a live action or a retained result. Its opaque numeric parts include the worker session and the producer's namespace, instance, generation and serial. Keys are process-local. File names, paths and translated descriptions can change independently. A new dispatch or recovery invocation receives a new identity. `StepId` identifies an activity and its phase transition. Progress and waits within a phase preserve that occurrence. Timestamps use the process monotonic clock.

An active dispatch owns the action throughout its functional execution. The projector follows qualified parent references across producers and can match the exact execution ID to its dispatch. A correlation remains available as `related`, even when its target has left the view. Independent roots become independent actions. A sampled child with an absent ancestor appears in `unattached_steps` when its parentage cannot be resolved. A known terminal dispatch cannot be revived by late telemetry.

The most deeply nested current stage is selected first. At equal depth, a transfer takes precedence, followed by specific stages and then general preparation or reading. Earlier start and stable identity break ties. `steps` preserves the remaining simultaneous work. Waiting and resumption update the same action. Quick stages can fall entirely between samples. Parents and children come from independently sampled inboxes.

The Orchestrator closes a dispatched action at the receipt boundary. Only its existing matching identity, verified effect and committed revision checks produce `Confirmed`. Failed, skipped, unconfirmed and interrupted dispatches retain their respective outcomes. `recent` merges bounded dispatch and producer results in descending finish order, retaining up to 64. A completed source read or recovery check describes that task's outcome. Durable user-visible file history remains accessible separately through `recent_synchronization_activity`.

## State and focus

`State` exposes lifecycle, operational activity, functional state, availability, convergence and attention together. Attention includes conflict and failure counts, pending item count, intervention and unconfirmed effects. The current audit's conflict count and the worker's count can describe overlapping sets. The projection reports the larger evidenced count. An exact union would require per-conflict identities from both sources. Root pending details retain up to 32 items. `source_waits` preserves the typed observation waits from source health.

The compact classification gives unavailability precedence, then reports lifecycle transitions. For active scopes it selects synchronizing for material actions, recovery or conflict recording, checking for other current work or an audit, then attention, synchronized, waiting or unverified. A synchronizing account with conflicts still carries the conflict count. A waiting action retains its reason and can retain focus. An operationally idle account without a positive audit remains unverified.

The focus order for a root and for the Engine is deterministic.

1. Upload, download, folder creation, move, rename, trash and shortcut projection.
2. Recovery and conflict recording.
3. Running observation, analysis and verification.
4. Running information updates, then preparation and reads.
5. Other waiting work.

Within one tier the projector prefers running work, continuity of the previous focus, a measured current step, earlier start and finally the qualified identity. All actions remain available in `actions`. Focus affects only presentation.

A root revision increases within its session. Account and Engine views carry connection-wide publication revisions, so account revisions can have gaps and continue across replacement. Subscriptions coalesce to the newest value. The connection rejects older revisions and publications from replaced sessions. Retaining an old `Arc` retains that immutable sample for its owner.

The global view counts bound starting, active and stopping sessions as active. Closed and never-started accounts stay in the roster until removal and are excluded from active work totals. Zero active accounts yields a stopped or not-started summary. Global confirmation requires at least one active account, fresh confirmation for every active account, and availability of all known accounts. An unavailable account prevents global confirmation while other accounts continue publishing. Account actions, counts and root measurements remain available through `EngineView.accounts`.

## Action and stage matrix

Rows describe observed branches. The functional path and available evidence determine which stages occur. A source phase, execution wait or storage transaction is published only while the producer reports it.

| Action | Functional source | Possible stages | Waits | Measurements | Completion and results |
| --- | --- | --- | --- | --- | --- |
| Prepare | Worker preparation, admission to ownership | Prepare, await resource | Ownership | Indeterminate | Span leaves current work when ownership is acquired or the worker stops |
| Check local changes | Local observation round | Read local tree, compare, hash, build and deliver observations | Worker, local resources, queue, next observation, retry | Files, directories, entries visited/completed, reused checksums, observations, bytes | Source completes, fails or is interrupted |
| Check remote changes | Remote observation and paginated collection | Check access, read folders or changes, read metadata, resolve parents, verify content, deliver | Authorization, provider, continuation, queue, refresh, retry | Requested/received pages, collected items, changes, directories, bytes | Source completes, fails or is interrupted |
| Analyze | Context construction, Analyzer dispatch and invocation | Read information, resolve identity, compare, analyze | Worker, context or storage for supporting work | Completed analyses at root scope and measured source counters | Invocation returns a decision or is interrupted. A decision can still require intervention |
| Download / upload | Create or update binary content on the destination | Check preconditions and destination, prepare transfer, transfer, hash, verify integrity, publish or apply, persist, confirm | Operator gate, storage, local I/O, authorization, provider or response | Independent read, received, written, submitted, attempt, confirmed and hashed byte counts when supplied | Dispatch receipt yields confirmed, failed, skipped or unconfirmed. Worker interruption is retained |
| Create folder | Create local or remote directory | Check destination and parents, apply, persist, confirm | Gate, destination, storage and provider as applicable | Requests, ancestors or indeterminate | Dispatch receipt |
| Rename / move | Apply name or parent change to an existing replica | Check identity, destination and version, resolve parents, apply, persist, confirm | Gate, storage, local I/O or provider | Requests, ancestors or indeterminate | Dispatch receipt |
| Trash | Recoverable local or remote trash operation | Check identity and scope, check preconditions, apply, verify, persist, confirm | Gate, storage, local I/O or provider | Checked items or indeterminate | Dispatch receipt, with refusal or recovery needs reflected in pending issues |
| Project shortcut | Create the local representation of a provider-native item | Read information, prepare destination, apply, publish, persist, confirm | Gate, storage, local I/O | Stage-local counters when available | Dispatch receipt |
| Update / read information | Identity registration, authorized association, independent storage access | Validate, read records, persist, confirm, roll back | Gate, storage mutex or lease | Records or indeterminate | Dispatch receipt for functional writes, storage outcome for independent access |
| Verify | Baseline confirmation, source-status update, refresh request, functional audit or post-effect verification | Dispatch, update status, request observation, compare, confirm, await confirmation | Fresh local, remote or both observations, item verification or pending assessment | Plan operations, audit item counts, measured checking stages | Receipt for baseline writes, audit result for the captured horizon, or release of the functional wait |
| Recover | Worker recovery and assessment of earlier operations | Read prior effect, reconcile, resume, verify, persist | Gate, storage, local I/O, authorization or provider | Recovery records, requests and measured child work | Check completes, fails, is interrupted or has inconclusive evidence |
| Record conflict | Persist a conflict and its supporting evidence | Check identity, archive, verify, persist | Gate, storage and applicable I/O | Records and measured child work | Persistence or failure ends the action. The unresolved conflict remains an attention condition |

The action and stage enums provide stable localization keys such as `sync.download`, `step.transfer`, `step.verify-integrity` and `step.persist`. The application supplies gettext translations and formats the structured item, units and quantities. A sampled Analyzer invocation also supplies the observed item origin, including local scan, local change or remote observation. Display names and root-relative paths are separate from those keys. The view carries no provider response bodies, SQL, OAuth credentials or raw error messages.

## Progress and convergence

`Progress` distinguishes unavailable, indeterminate, partially known and determined measurements. `primary` selects the stage's preferred displayed quantity when available. A download selects bytes received and an upload selects cumulative bytes submitted. Durable confirmation, bytes submitted this attempt, local writes and hashing are separate counters. Source collection can expose both item and page counts. A known plan limit counts confirmed operations. Each account preserves its own units.

A completed transfer remains available in `last_transfer` while its bounded source record is retained. The current integrity or persistence stage then supplies its own progress. Action progress stays indeterminate for material operations because bytes measure only the transfer. For running transfer samples at least 200 ms into a phase, the producer's received bytes or attempt-submitted bytes divided by elapsed phase time can supply a mean bytes/second value. The contract publishes no ETA, weighted stage percentage or cross-account percentage.

An autonomous or explicit audit uses the existing captured-replica criteria, root identity check and execution lease. The Engine associates the result with the session, effect epoch and captured evidence revision. Capture reuse with unchanged evidence, Inventory records and epoch preserves that revision. A changed capture, rebuilt context or a new effect epoch invalidates the previous horizon. A closed worker's evidence remains history. A new worker starts without it.

A root can report unverified, checking, confirmed at the known horizon, stale, pending work, or unable to confirm. Pending work, failures, unavailability and shutdown prevent a positive summary. `audit_in_progress` and the last audit's `current` flag remain inspectable even when one of those conditions takes precedence. A later verification wait has its own session-local episode and ID. A confirmed file operation never proves whole-root convergence.

The Orchestrator schedules audits autonomously after healthy complete captures, delivered
rounds and functional work settle. Any Engine client can still request an audit through the
same worker admission. Overlapping requests for the same session and unchanged horizon share
a completed result; a request made after completion can recheck root identity and storage.
Reads, publication and subscriptions never initiate audits. Whole plans, recovery and assisted
conflict writes share account-local admission with verification, so a running audit cannot
cause their nonblocking Inventory execution lease to fail. Pending synchronization commands
have priority. Stop drains an executing audit and rejects its result; replacement cannot
inherit it. An unchanged attempted horizon is not automatically retried after a negative
result or failure. See [Orchestrator](ORCHESTRATOR.md#autonomous-convergence-admission) for
eligibility, invalidation and retry boundaries. GUI selection and subscriber lifetime do not
participate in this policy.

## Validation and cost

Controlled tests exercise the public contract with the real reporting inboxes, paused executor fixtures, simulated Drive responses and the connection lifecycle. They cover simultaneous source and material actions, scoped parent links and correlation-only peers, download and upload bytes, wait/resume, integrity and storage stages, unconfirmed effects, worker interruption, retained conflict details, a positive functional audit, expiry of its horizon, independent account progress, replacement, removal and non-Tokio callers.

The timing fixtures run in the GNOME 50 SDK with the manifest's stable Rust extension and Cargo's debug test profile. The consolidation fixture feeds 4,096 analyses and 32 paired source samples per trial. The public fixture alternates 2,048 root revisions between two accounts with one dispatched download per root. It uses one warm-up and seven measured trials. An active account cursor consumes its own account's updates. A global cursor consumes every update. Slow cursors read the latest value only after a trial.

| Public fixture mode | Median per revision | Minimum–maximum trial mean |
| --- | ---: | ---: |
| Project one root | 4.374 µs | 4.338–4.427 µs |
| Publish account and global, no cursors | 8.651 µs | 8.608–8.665 µs |
| One account cursor | 9.036 µs | 9.009–9.075 µs |
| One global cursor | 9.249 µs | 9.234–9.269 µs |
| Four account and four global cursors | 10.938 µs | 10.627–12.923 µs |
| Eight slow cursors | 8.547 µs | 8.533–8.753 µs |

In the separate internal fixture, median elapsed time was 50.217 ms for the module workload, 50.392 ms with unread consolidated snapshots and 50.669 ms with a snapshot read at each publication. The fixtures use different workloads and denominators. The public timings include projection, roster composition and the selected reader behavior. Each accepted revision generated one account publication and one global publication.

Across 256 acknowledged updates, latency from the synthetic root timestamp to a subscriber on another executor was 10.325 µs median and 13.404 µs at p95. Production also incurs producer sampling, the supervisor's approximately 200 ms cadence for ordinary updates and executor scheduling. Rapid stages may be coalesced before public projection.

Linux child-process resource usage for the complete public fixture was 0.852 s user CPU, 0.015 s system CPU and 29,324 KiB peak RSS, including test setup. Revisions allocate stage, action and roster collections. Each cursor read clones an `Arc`. The publisher keeps one current account value per known account and one current global value. A consumer retaining earlier values controls its own additional memory use. Per-revision allocator calls, maximum account cardinality and production notification latency were not profiled.

To reproduce the two measurements in the development SDK, run the following commands from the repository.

```sh
cargo test -p drivesync-engine --lib --offline consolidated_publication_cost -- --ignored --nocapture
cargo test -p drivesync-engine --lib --offline public_view_publication_cost -- --ignored --nocapture
```

The workspace validation on 2026-11-28 passed formatting, Clippy with warnings denied, workspace tests, private-item rustdoc and documentation tests in the development SDK. The workspace run included 787 passing tests and 42 ignored tests. Both timing fixtures ran separately. The isolated real-account probe verified roster publication for the saved test account. A read-only Drive metadata query returned `Accounts(CredentialMissing)` under the Devel sandbox identity. Live transfer and installed-GUI acceptance remain unverified for this revision.

## Desktop consumers

DriveSync publishes a read-only projection of this view on the user session bus. It uses the same global subscription, Engine classification, convergence, featured selection and counters described above. Item names and account labels are omitted unless the user enables sharing in preferences. See [Desktop integration](DESKTOP_INTEGRATION.md) for the versioned bus name, object path, interface, snapshot model and privacy rules.
