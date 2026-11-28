# Analyzer

The Analyzer evaluates a consolidated `File` supplied by Orchestrator. Validation checks its
scope, identities and persisted evidence. Comparison evaluates both observations against the
confirmed baseline. Reconciliation uses those results to produce a decision and, where
applicable, checks the feasibility of its proposed operations. Workspace projections, conflict
choices and recoverable trash use specialized decision paths. The Analyzer runs synchronously
and uses only the supplied facts. Orchestrator owns admission, pending items and coordination,
Operations owns execution, and Inventory owns durable state.

## Instrumentation

| Moment | Reported evidence |
| --- | --- |
| Entry with an admitted item | Start counter, monotonic start, current item and scoped activity reference |
| Computation in progress | Running state, active count and bounded current-item view |
| Decision returned | Exclusive decision outcome, available reason and execution assessment, complementary evidence and planned actions |
| Completion | Completion counter, last analyzed item and decision, duration and latency distribution |
| Guard retired without a decision or inbox closed with active work | Interrupted counter and last observed interruption |

Receiving the item and starting the computation happen at the same synchronous entry point.
Validation, comparison, decision selection and feasibility can run in the same call with early
returns. They do not emit separate progress events. The last completed item includes its known
identity, display name or path, kind, observation origin, decision and monotonic completion
time. The active view is separate and is empty after the analysis returns. A high-latency
analysis remains visible in the active view and contributes to the maximum and upper latency
buckets. No per-analysis timer, task or promotion is needed.

## Snapshot contract

One in-memory inbox belongs to a worker session for one account and synchronization root.
A snapshot carries the scope and session, idle/running/closed state, monotonic revision and
timestamp, current work, the last completion or interruption, and session totals. Pull reads
return the current revision. Consumers may skip intermediate revisions and compare revisions
only within the same session. The supervision loop handles sampled notifications independently
of the functional queue. The worker projects the Analyzer's terminal summary into
`SynchronizationStatus.work.analysis` immediately, preserving the public item, kind, origin
and analysis count while an operation is running. Files rejected before analysis and reused
decisions do not increment the count.

| Metric | Unit and interpretation |
| --- | --- |
| Started, in progress, completed, interrupted | Analysis invocations. Completed and interrupted both retire active work. The same item can contribute repeatedly. No distinct-item estimate or unbounded identity set is maintained. |
| Decision distribution | One of `NoOp`, `Defer`, `Conflict`, `Ready`, `Adopt`, `InvalidInput` or `Unsupported` per completed call. Defer and conflict are legitimate terminal decisions. `Adopt` can represent a required authorization or carry an adoption plan. |
| Reasons and conflict dimensions | One primary cause for each defer or conflict and a separate last defer reason. Attribute conflicts can contribute multiple dimensions. Identity conflicts, existing unresolved conflicts and initial collisions use the evidence available on the selected decision path. |
| Evidence and checks | An indeterminate comparison contributes once per affected side and attribute. Structural inconsistencies and failed execution checks use bounded categories. Examples include incomplete presence evidence, unresolved identity, missing version, unresolved destination or parent and unavailable capabilities. An indeterminate comparison establishes neither confirmed absence nor incompatibility. |
| Determined plans and operations | One plan for each decision with a nonempty operation list, and one increment per returned action. Registration, adoption and convergence confirmation have their own actions. A single plan may determine several actions. Admission, execution, verification and persistence are subsequent events owned by other modules. |
| Duration and frequency | Accumulated and maximum elapsed time, and inclusive buckets of 1, 5, 10, 25, 100, 500, 2,000 and 10,000 μs plus overflow. Measurement runs from recorded start to return of the decision, including the start notification overhead. Completion rate divides completions by session age at the snapshot timestamp, including idle periods between updates. |

Reason categories come from the branch that returned the decision or from the existing
machine-readable validation and execution checks. Evidence and dimensions overlap with
decision outcomes and do not form a second exclusive decision distribution. Initial collisions
retain a combined category when the decision establishes only that content or kind differs.
An observed conflict can be recorded subsequently by Inventory or handled by Operations.
The Analyzer counts the decision independently of those outcomes. The Orchestrator retains
responsibility for the age, resolution and current state of pending items.

### Sampling and limits

The inbox uses the shared reporter's 200 ms sampling interval. A notification marks the view as
updated. The supervisor's existing 100 ms maintenance tick can publish a trailing update after
the sample interval, and closure publishes immediately. Coalesced updates retain their
aggregate contributions. Publication count measures notification attempts accepted by the
sampler. The notification primitive keeps one pending wake, so one read can incorporate
multiple publications.

The current view holds at most eight entries and keeps a single last completion and a single
last interruption. The current Orchestrator calls the Analyzer serially, so it ordinarily needs
one active entry. No 256-entry history accompanies the aggregate snapshot. Saturation omits
individual active entries while retaining their counts and completed outcomes. Producers
serialize short in-memory updates and do not wait for a recipient to drain a queue, format
diagnostics or perform I/O. Closing the inbox retires active entries, accounts for interruption
and rejects further updates to that session.

### Correlation

An `ActivityReference` identifies a module, producer, account, root, session and activity ID.
The optional parent asserts hierarchy. The optional correlation connects related work.
References supplied to the Analyzer must match its account and root. Analyzer references must
also match its session when passed back to the same inbox.

The Analyzer correlates source submissions with their Detectors delivery batch, where
available. That batch belongs to the same delivery activity as contextualization and can
carry inputs derived from multiple observations. Orchestrator uses the resulting Analyzer
reference as correlation for Operations execution and conflict recording. Operations preserves
that reference when reporting child activities or supplying its own active parent to Inventory.
Submissions without a source reference remain unlinked on the incoming side. New captures
requested after effects can cover multiple items and carry no unique analysis reference.
Bounded retention means a reference can outlive the corresponding activity record. References
are diagnostic metadata and have no role in decisions or persistence.

### Diagnostics and performance

Set `DRIVESYNC_TRACE_ANALYZER=1` to emit sampled session totals through the shared off-thread
diagnostic writer. Logs include decision and reason distributions, indeterminate comparisons,
conflicts, determined actions, timing, omitted active entries and coalesced updates. They use
a process-local session number and exclude names, paths, item/provider identifiers and raw
evidence. A busy writer may skip intermediate records. Snapshot totals remain authoritative
for the observed session.

Run the controlled benchmark in the manifest's GNOME SDK and Rust extension.

```sh
cargo test -p drivesync-engine --release --offline benchmark_analyzer_observability -- --ignored --nocapture
```

The benchmark uses fixed inputs across two scopes, including unchanged items, incomplete
comparison and coverage, missing version, conflicts, and single- and multi-operation plans.
After 8,000 warm-up calls per mode, five rounds alternate the mode order with 80,000 calls per
mode and round. Modes measure direct analysis, telemetry production, production with concurrent
snapshot reads, and snapshot reads with diagnostics. Readers follow sampled notifications and
the same maintenance cadence as the supervisor. The timed loop includes lightweight per-call
measurement in all modes. The comparison measures wall time, completion rate, latency
percentiles and publication frequency.

Measured in release mode in GNOME SDK 50 on an Intel Core i5-13420H. Values are medians of
five rounds, with the round range in parentheses. Publications include both final close
notifications.

| Mode | Wall time (ms) | Analyses/s | p50 / p95 / p99 (µs) | Publications |
| --- | ---: | ---: | ---: | ---: |
| Direct analysis | 217.26 (216.13–218.63) | 368,228 | 3.281 / 3.622 / 3.818 | 2 |
| Telemetry producer | 248.03 (243.15–253.21) | 322,540 | 3.686 / 4.110 / 5.300 | 6 |
| Producer and snapshot readers | 244.12 (241.71–258.09) | 327,712 | 3.632 / 4.076 / 4.342 | 6 |
| Producer, snapshot readers and diagnostics | 242.21 (241.53–248.54) | 330,292 | 3.600 / 4.046 / 4.641 | 6 |

Direct analysis publishes nothing during the timed loop. Producing telemetry added 30.77 ms
per 80,000 calls in this fixture, a 14.2% increase over the direct median. The three instrumented
wall-time ranges overlap, so the run does not establish a separate cost for readers or
diagnostics. The benchmark measures the Analyzer in memory and includes creating display
metadata in the instrumented modes. CPU time, peak memory and allocation counts were outside
the measurement. The results describe these fixed inputs and do not estimate end-to-end
synchronization throughput.

## Validation

Targeted tests compare the entire decision with and without the observing entry point across
all decision outcomes. They exercise the lifecycle, counter units, decision reasons, evidence,
conflict dimensions, terminal item metadata, isolation, stale updates, sampling and concurrent
saturation. Coordination tests check the existing status projection while Operations is active
and verify that Inventory receives the Operations parent alongside the Analyzer correlation.

In GNOME SDK 50 with the manifest Rust extension, workspace formatting, Clippy with warnings
denied, tests, private rustdoc generation and doctest invocation passed in offline mode where
applicable. The standard workspace test run passed 781 tests with 40 ignored. The Analyzer
benchmark was one of the ignored cases and passed when run separately. The workspace has no doctest cases. This validation used
controlled fixtures and an isolated Broadway display for GTK. Installed-app and live-provider
acceptance were outside this validation.
