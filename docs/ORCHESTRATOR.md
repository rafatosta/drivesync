# Synchronization Orchestrator

Reconstruction step 8 connects the existing contracts and publishes an account-scoped
`SynchronizationStatus`. The Engine owns lifecycle and account leases. Detectors owns
`Observation -> Context -> File`. Only Orchestrator invokes its private Analyzer and
Operations. Accounts, OAuth, Provider, and saved-folder formats remain intact.

## Application boundary

The public Engine API adds `start_synchronization`, `start_synchronization_with_initial_association`, `stop_synchronization`,
`synchronization_status`, and `subscribe_synchronization`. Starting takes an account,
absolute local root, and opaque remote root ID. It derives a stable synchronization scope
from the length-delimited account ID, remote ID, and raw local path bytes; the identity is
never derived from a path alone. The provider is resolved from Accounts, not selected by
the caller. Identical active configuration is idempotent. An active scope must stop before
its roots or initial-association policy can change. Different active accounts cannot configure
overlapping local trees. The initial-association start method grants permission only to that
exact worker session; ordinary/dashboard startup always uses false. Permission is not saved.

Synchronization Inventory files live in a dedicated `<accounts-directory>.synchronization`
sibling directory. Opening a scope neither migrates nor changes Accounts storage. Each
Inventory lookup/write retains account and synchronization-root isolation. Startup validates local access and creates no baseline. Once the worker is installed,
read-only sources acquire their own authorized sessions and publish observations.

Each account has a bounded queue of 32 `File` values and one sequential worker. Private
`Engine::observe` passes normalized observations through Detectors/Context before admission;
raw observations and operation plans are not public application commands. Producers get
backpressure and stopped workers reject further work. [Functional sources](OBSERVATION_SOURCES.md) now supply initial scans, continuous local
polling and Google observation through the same Detectors/Context File facade.

## Plan coordination

For each scoped `File`, Orchestrator invokes the pure Analyzer once:

- `Ready` executes an executable plan in dependency order.
- `NoOp` performs no write and does not manufacture a baseline.
- `Defer`, `Conflict`, `Unsupported`, and `InvalidInput` publish an explicit blocker.
- `Adopt` executes its metadata plan only when the Analyzer and worker session explicitly
  authorize it; otherwise it publishes AdoptionRequired. Orchestrator copies the exact planned
  candidate evidence into the request and never writes Inventory itself.

Each dispatched step gets a cryptographically random execution ID. Its result must match the
execution ID, item, and action and include a verified effect plus a committed, advancing
Inventory revision before any dependent step can run. Confirmed local/remote state, paths,
identities, remote version, and Inventory revision refresh subsequent request preconditions.
The action, destination, and dependency choices remain the Analyzer's plan. Missing receipts,
failed writes, skips, failures, or uncertain effects stop that plan. There is no blind replay,
automatic merge, or invented evidence for an unknown side.

FIFO items captured before an earlier operation may have stale revisions. Operations rejects
those preconditions and the status requests a fresh observation; Orchestrator does not rerun
source reads or infer a replacement plan. Current blockers are held by item identity so an
unrelated NoOp cannot conceal an unresolved item. This is current status, not durable issue
history or a recovery scheduler; durable execution facts remain in Inventory.

## Lifecycle and status

Workers hold the connection owner's read lease throughout an active item's plan. Disconnect
serializes against scope start/replacement, stops the account's worker, waits for its current
operation, then removes credentials through Accounts. Other active account operations or
sign-in attempts can still prevent removal through the existing ownership gate.

Stop closes admission, discards queued unexecuted files, and lets the current operation
produce its real receipt before stopping. No dependent step starts after stop is requested.
Dropping the last worker handle requests stop; an abrupt Engine/runtime shutdown can leave
`Running`/uncertain Inventory records. [Stage 3](https://github.com/rafatosta/drivesync/blob/07471f09e771233a8009dc09cc017f7489d249a3/docs/FUNCTIONAL_CORRECTION_STAGE_3.md) reconciles
active records before consuming observations on the next scope startup. Unknown effects remain
blocked; failure to enumerate recovery blocks all mutation admission for the scope. A supervisor publishes
`Failed` and releases stop waiters if the worker panics. Failed work is never reported as Idle.

`SynchronizationSubscription` is a coalescing latest-state feed that can be awaited from GLib
without a caller Tokio runtime. It exposes account, lifecycle, actual activity, current item,
the dispatched operation identity/item/display name, measured operation-count progress, typed blocker, and UTC timestamp, without sessions or
provider diagnostics. It is not an event log: rapid intermediate transitions may coalesce.
Idle means no pending plan for observed items; it does not prove whole-tree synchronization.

The dashboard prepares completed saved scopes and subscribes for the selected account.
Selection changes and widget teardown cancel its previous listener. Preparation failure
leaves accounts and saved choices intact. The Stage 12 presentation uses controlled components
and a replaceable public-API adapter. Download activity is indeterminate: operation counts are
not transfer bytes. Incremental component telemetry is bound to account and operation IDs.
Only a positive captured-scope synchronization audit can produce the synchronized title; the
adapter consumes the Engine-published convergence state. A changed functional horizon
invalidates the previous proof; presentation-only snapshots do not. This remains a coalescing feed, not a complete operation history. See
[Stage 12](https://github.com/rafatosta/drivesync/blob/07471f09e771233a8009dc09cc017f7489d249a3/docs/FUNCTIONAL_CORRECTION_STAGE_12.md) for evidence and installed-GUI limitations.
Folder changes stop and replace the prior
scope before activating the newly saved one.

## Internal synchronization snapshots

The sequential worker still owns admission, ordering, leases, dependencies, receipts and
the existing functional blocker map. A root-local supervisor reads the four module
contracts and publishes an immutable `RootSnapshot`. The connection projects each accepted
root revision into shared account and Engine views. Each account currently owns one
configured root. See the [public synchronization API](SYNCHRONIZATION_API.md). Stopped sessions remain inspectable while present in the roster. Replacing a
session creates new revisions and activity namespaces for that root. Other accounts retain
their snapshots and counters.

The root view combines lifecycle, functional coordination, current and recent coordination
activities, pending items, plan dependencies, progress coverage, source summaries and the
latest completed autonomous or explicit audit in that session. Operational activity can coexist with
verification waits, blockers and attention conditions. For example, an execution heading
toward persistence can appear alongside a source retry and an unrelated pending conflict.
The worker records preparation, ownership, recovery, source updates, admission, analysis
dispatch, execution coordination, conflict persistence, refresh requests and evaluation.
The modules report the work they perform, including transfers, verification, recovery,
queries, mutex waits, leases and writes.

The coordinator gives its activities a session-scoped `ActivityReference`. A detector
delivery is correlated with analysis when the delivery reference is available. The
analysis dispatch span is the Analyzer's parent and the completed analysis can correlate
one or more subsequent operation steps. Each step's coordination span parents the
Operations execution. Operations activities retain their own hierarchy and pass their
references to related Inventory work. References can outlive bounded records. A new
observation is related to a previous operation only when the originating contract carries
that relationship.

### Functional interpretation and progress

Pending entries are read from the existing worker map. Their typed reasons and original
timestamps survive equivalent re-evaluations. The view includes a bounded sample of
pending details and counts the full map. Item identifiers are omitted for invalid input,
which may have arrived with a different scope. Source reports and complete-capture flags
come from the worker. Resource waits are available in the corresponding activity record,
such as ownership, provider response or Inventory mutex. A functional blocker can coexist
with an admitted plan for another item.

Queue depth is sampled from occupied command-channel capacity. It includes source and
capture commands along with files. A command being handled, including one waiting for the
ownership lease, is outside that count. Analysis plans are distinct from operations
admitted after the source gate. The worker tracks admitted, dispatched, verified and
persisted, dispatched without a confirming receipt, and abandoned before dispatch.
During a plan the snapshot shows its exact size, confirmed steps, the dispatched step
and waiting-step count. Pending dependency counts inspect the functional plan and
the `completed` receipt list. Step and dependency details are bounded. There is no
separate backlog of Analyzer decisions or operation candidates.

Plans have determinate operation-count progress during execution. Collection pages,
item counts, transfer bytes, verification, application and persistence remain in their
source records with their own units and optional totals. Root-level work is dynamic.
Its progress is partially known when a plan or a module exposes measured activity,
indeterminate otherwise, and unavailable after closure. There is no root-level percentage,
combined count across units or ETA.

An idle worker can have unproven whole-tree convergence. The state reflects current
functional coordination and source health. A positive `SynchronizationAudit.initial_complete`
attests convergence at the audit's captured horizon. The supervisor preserves that evidence
separately, including the audit epoch and monotonic request time. Its presence alone does
not assert that subsequent observations are covered. The existing Detector Context audit retains
all original checks and remains the only producer of this evidence. The supervisor
issues no audit or Inventory queries. A result for a replaced worker cannot update the new
session. The public `SynchronizationStatus`, `work`, `pending`, subscriptions and recent
activities retain their existing projection paths.

### Autonomous convergence admission

The sequential Orchestrator worker owns scheduling. After queued commands have drained,
it considers an audit only when the root has an expected identity, both sources are healthy
and not scanning, complete captures cover the current effect epoch, both completed-round
barriers have been delivered, and there are no blockers, recovery failures or refresh
barriers. These conditions permit scheduling, not convergence. Root identity and persisted
pending effects/conflicts are still checked by the original read-only audit.

A per-session asynchronous admission gate covers worker recovery, whole plans, audits and
assisted conflict choices. Normal commands win over a scheduled audit. After acquiring the
gate and connection ownership, the worker rechecks its queue before starting verification.
A mutation arriving during verification waits for completion; the blocking audit is drained
before admission is released, including on stop. Conflict resolution releases the sessions
map before waiting, rechecks that its worker is active, holds admission through its Inventory
write and effect-epoch invalidation, and requests the existing observation refresh.
The worker drains admitted choices before publishing termination. Independent accounts have
separate gates. Inventory's nonblocking execution lease and database schema are unchanged.
The order is account admission, connection ownership (worker), Context round (audit),
Inventory execution lease, then Context captures/database access as before.

Explicit requests enter the same worker queue and are coalesced while waiting. A cached result
is shared only if its evidence revision and effect epoch still match and it completed after
all bundled request times. A later explicit request therefore forces a new check. Automatic
scheduling remembers the last attempted revision/epoch, including negative results and
failures, so an unchanged horizon cannot trigger a retry loop. Loss of capture coverage
rearms this attempt state; otherwise another functional horizon or explicit request is
required. There is no audit timer, new provider scan, subscriber-triggered work or per-snapshot
Inventory query. Continuous synchronization work deliberately defers verification.

Session ownership supplies account/root/session identity; the cache key uses captured evidence
revision and effect epoch, never publication revision. Stop or a changed key rejects a result;
old evidence may remain historical and public projection checks its freshness. A replaced
session owns different coordination state. Capture reuse and presentation changes preserve
proofs. Scheduling/waiting is not reported as running. Actual execution uses the existing
Detector audit activity, its scoped identity, real Context/Inventory stages and item counts,
and the public Verify action. The supervisor only samples and publishes. A negative audit
is not a material operation failure; storage/read failures remain visible as inability to
confirm. External Inventory contention is not hidden or retried continuously.

`DRIVESYNC_MEASURE_SYNC=1` records `convergence_audit` execution time through existing performance
instrumentation. This includes Context/Inventory acquisition and comparison, not queue wait.
No separate CPU, memory or admission-latency guarantee follows from this measurement.

### Publication and retention

The supervisor reuses the 100 ms maintenance tick, sampling consolidated updates at about
200 ms. Readiness, stop requests and terminal publication bypass ordinary sampling.
A single latest-value subscription coalesces revisions for absent or slow consumers. An
internal reader receives an `Arc` and cannot hold the underlying watch borrow. Workers
never await consumers. Unchanged source views are shared across revisions. Sequence
numbers in module contracts continue to order records within their respective producers.
Root revisions and timestamps are monotonic within one session. Source snapshots carry
their own revisions and read times. These are independent observations, so a consolidated
revision does not establish an atomic cut across modules or across accounts.

The coordinator keeps one active span, the latest 32 terminal spans and a separate bounded
history of 32 dispatch receipts. Detector and Operations views retain 32 terminal records each. Inventory exposes terminal records still
present in its bounded publication ring. The Analyzer exposes its last decision, current
analyses and finite distributions. Source omissions and evictions describe diagnostic
coverage, independent of the worker's functional discard counts. Pending and dependency
details are capped at 32 entries. Snapshot retention inside the supervisor stays constant
with the number of processed items. Consumers control how long they hold older immutable
snapshots.

`DRIVESYNC_TRACE_ORCHESTRATOR=1` reports revisions, lifecycle, coordination phase, queue
depth, blocker count, refresh state and coordination-history evictions. The shared
diagnostic writer bounds outstanding stderr work. The trace uses an opaque session
number and excludes scope identifiers, paths, credentials, provider responses and payloads.

### Responsibility matrix

| Information | Owner | Unit and scope | Form | Aggregation and availability | Completion |
| --- | --- | --- | --- | --- | --- |
| Lifecycle and coordination | Orchestrator | Activities per root session | Current and recent | Account and Engine compose root views. Brief spans may appear only in history. | Coordination span returned or was interrupted. |
| Queue, plan and dependencies | Orchestrator | Commands and operation steps per root | Instantaneous | Capacity occupancy is sampled. Plan counts are available during dispatch. | A confirmed step requires the verified effect and advancing committed receipt. |
| Operation admission and receipts | Orchestrator | Steps per root session | Cumulative | Each step enters each applicable counter once. Recovery remains separate. | Receipt counts use the functional verification rule. |
| Blockers and pending evidence | Orchestrator | Items per root session | Instantaneous | Full counts and bounded details, with original wait time. | Worker evidence resolves or closes the condition. |
| Capture, context and scans | Detectors | Activities, items and pages per source generation | Current and recent | Local, remote and shared records retain their identities. Scans and totals may be unavailable. | A source activity ended. Functional coverage uses the worker's complete-capture evidence. |
| Analysis and decision distributions | Analyzer | Invocations and decisions per root session | Current and cumulative | Bounded distributions and last result. Planned steps are reported separately from admission. | Analyzer produced a decision. |
| Transfer, execution and recovery | Operations | Stage-specific units per operation and root session | Current and recent | Bytes, pages and counts stay in their own records. Some totals are unknown. | Transfer, effect, persistence and terminal execution state are distinct. |
| Lookup, mutex, lease, and persistence | Inventory | Lookups, transactions and records per root session | Current, recent and cumulative lookup totals | Lookup results can exist without a promoted activity. A result can be unavailable or evicted. | Inventory reports the actual read outcome or transaction result. |
| Convergence proof | Functional audit | Captured horizon per root session | Latest autonomous or explicit audit | Scheduled by the worker without a consumer. No cross-root proof is inferred. | `initial_complete` applies to the audited horizon. |

### Performance fixture

In the GNOME SDK 50 development sandbox on an Intel Core i5-13420H, the ignored
`consolidated_publication_cost` fixture runs 4,096 identical Analyzer invocations and stages
two detector scans every 128 invocations. Each mode uses one warm-up and seven measured
trials. Durations are elapsed wall time in a debug build with no real provider or database
I/O. There are 32 sampled publications in each consolidated trial. The active reader clones
the latest immutable snapshot after each publication.

| Mode | Median | Minimum–maximum |
| --- | ---: | ---: |
| Module contracts | 49.84 ms | 49.71–51.81 ms |
| Consolidation without reads | 50.70 ms | 50.06–51.24 ms |
| Consolidation with reads | 50.23 ms | 49.65–52.56 ms |
| Consolidation with reads and diagnostics | 50.66 ms | 50.47–50.88 ms |

The measured medians differ from the module-only baseline by approximately 0.8–1.7%.
The ranges overlap. This fixture isolates sampled composition and reading from the
existing module instrumentation. It does not measure the cost of production coordination
spans, asynchronous provider transfer, contention across active accounts, blocked stderr
completion, CPU, peak memory or allocation counts.

## Current acceptance boundary

Step 9 now starts functional observation sources and joins current sides only through a known
Inventory identity. Partial sources suspend execution admission. See [source behavior and
limits](OBSERVATION_SOURCES.md). [Functional correction Stage 2](https://github.com/rafatosta/drivesync/blob/07471f09e771233a8009dc09cc017f7489d249a3/docs/FUNCTIONAL_CORRECTION_STAGE_2.md)
adds atomic identity registration, authorized adoption and baseline confirmation. Unilateral
registration alone does not confirm convergence. [Stage 4](https://github.com/rafatosta/drivesync/blob/07471f09e771233a8009dc09cc017f7489d249a3/docs/FUNCTIONAL_CORRECTION_STAGE_4.md)
now adds initial remote directory/download plans after registration and requires confirmed
parents before child dispatch. A directory receipt requests a fresh local source round to
re-evaluate waiting children, without an external edit. Unknown counterparts,
ambiguous adoption, missing authorization and unresolved destinations still block explicitly.
Orchestrator does not duplicate Context or Analyzer logic to bypass those limitations.

Coordinator tests use the real Analyzer and controlled Operator receipts. Connection/source
tests use synthetic OAuth, an isolated vault, temporary local data, and loopback HTTP. These
checks do not establish live Google Drive, portal, or installed-Flatpak acceptance. The Stage 2
report separately records real test-account Engine checks inside a Devel Flatpak build sandbox.
Stage 4 additionally records real three-level initial downloads and another Engine process
reopening the same scope without duplicate operations or baseline rewrites.

[Stage 5](https://github.com/rafatosta/drivesync/blob/07471f09e771233a8009dc09cc017f7489d249a3/docs/FUNCTIONAL_CORRECTION_STAGE_5.md) adds initial remote creation/upload plans. A verified
remote creation wakes the remote producer; the resulting current capture resolves waiting
children against confirmed parent IDs. Startup recovery can continue a validated incomplete
upload session under exclusive account execution ownership and optimistic checkpoints.

[Stage 6](https://github.com/rafatosta/drivesync/blob/07471f09e771233a8009dc09cc017f7489d249a3/docs/FUNCTIONAL_CORRECTION_STAGE_6.md) invalidates inputs by an epoch sampled before source
collection, wakes both producers after effects or stale preconditions, and rechecks pending
recovery when the remote source returns. Captures started before an effect cannot release the
post-effect barrier; older-than-baseline remote versions defer. NoOp still performs no write.

[Stage 7](https://github.com/rafatosta/drivesync/blob/07471f09e771233a8009dc09cc017f7489d249a3/docs/FUNCTIONAL_CORRECTION_STAGE_7.md) orders parent records before descendants and executes combined rename/move/content plans using verified intermediate receipts. Descendant path refresh remains a verified metadata transaction.

[Stage 8](https://github.com/rafatosta/drivesync/blob/07471f09e771233a8009dc09cc017f7489d249a3/docs/FUNCTIONAL_CORRECTION_STAGE_8.md) records incompatible attributes as durable conflicts, merges disjoint attributes through verified receipts, and keeps uncertain effects ahead of new conflict decisions. Choice submission refreshes sources; only verified convergence retires a conflict.

[Stage 9](https://github.com/rafatosta/drivesync/blob/07471f09e771233a8009dc09cc017f7489d249a3/docs/FUNCTIONAL_CORRECTION_STAGE_9.md) applies explicit per-item projection, name and special-file policies. Unsupported entries do not prevent independent supported items from progressing; raw provider names remain distinct from derived local filenames.

[Stage 10](https://github.com/rafatosta/drivesync/blob/07471f09e771233a8009dc09cc017f7489d249a3/docs/FUNCTIONAL_CORRECTION_STAGE_10.md) adds opt-in recoverable trash propagation, conservative empty-folder checks and durable trash recovery. Complete absence alone never authorizes deletion; provider scope exit/access loss and local movement without a retained trash receipt preserve data. Normal startup keeps propagation disabled.

[Stage 11](https://github.com/rafatosta/drivesync/blob/07471f09e771233a8009dc09cc017f7489d249a3/docs/FUNCTIONAL_CORRECTION_STAGE_11.md) records installed and real-account acceptance separately from controlled tests. Writer admission binds filesystem identity across restarts and excludes overlapping/same-provider writers; the public synchronization audit requires complete captured convergence rather than an idle queue. Portal-root and default sandbox-trash limits remain explicit.

## Current work and pending verification

Public `SynchronizationStatus.work` contains independent local/remote collection telemetry
and the last completed Analyzer result (name/path, kind, observation origin and analysis
count). The worker projects this item and count from the Analyzer's terminal summary. The
supervisor handles sampled Analyzer notifications for internal diagnostics.
[Analyzer observability](ANALYZER.md#snapshot-contract)

The status supervisor consumes a scoped Detectors activity inbox and projects local
and remote scan summaries while the worker executes operations. The functional queue carries
coverage and the other evidence needed for decisions. [Detector observability](OBSERVATION_SOURCES.md#detector-observability)

The supervisor also consumes Inventory's independent bounded account/root inbox. Its activity
snapshot stays internal and does not change the public synchronization status projection. See
[Inventory observability](INVENTORY.md#observability-contract).

`pending` identifies an unresolved observation wait separately from current work. Its `since`
is the first publication of the same item and wait reason in the worker session; repeated
analysis and source updates do not reset it. Attribute comparisons expose typed missing
local/remote evidence (presence, type, content, name, parent or trash state), without raw
provider diagnostics. A fresh complete comparison clears the wait. Restarting the worker
starts a new in-memory waiting interval; Inventory remains the authority for operation receipts.

`orchestrator/pending.rs` owns evidence-based retirement and execution retry admission.
A source sends a completion barrier after delivering every File in its capture. Only completed
local and remote batches at or beyond the current mutation epoch may retire a local-only
`FreshObservations` wait: its path must be absent from the capture and from registered current
and baseline locations. Partial/unavailable rounds, tracked items, conflicts and recovery
conditions are never discarded by this rule. Pending-effect recovery suspends retirement.
The completed pair also releases satisfied mutation-epoch refresh guards, including empty scopes.
No filesystem/provider writes or periodic audit are needed for this reconciliation.

Failed/skipped executions retain their blocker while unchanged actionable evidence is held.
Retryable failures use a 5, 10, 20, 40, then 60 second admission delay; nonretryable failures
wait for changed evidence. Capture generations, Inventory revisions and terminal journal
receipts alone do not reopen execution. Changed evidence permits immediate reanalysis,
and verified success or a conclusive NoOp removes retry admission state. This prevents an
operation failure from sustaining a producer-refresh/execution feedback loop.

The dashboard shows collection and the last analyzed item separately from this pending item.
Waiting alone has no animated transfer bar. The elapsed waiting time comes from `pending.since`,
not redraws or watch notifications. Remote directory content uses its own MIME-derived kind;
an unknown local type must not manufacture a remote binary checksum requirement.
