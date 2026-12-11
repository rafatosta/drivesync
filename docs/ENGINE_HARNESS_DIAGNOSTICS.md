# Engine Harness diagnostics

Read this after a scenario failure or when changing report collection. Start with the original failure and stage; consult the [Harness guide](ENGINE_TEST_HARNESS.md) for commands and [design](ENGINE_HARNESS_DESIGN.md) for independent invariants and causal ordering.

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
Compare findings with the scenario's independent assertions, provider mutation evidence and unresolved Inventory work. The executable [known-issue scenarios](../engine/src/connection/harness/scenarios/known_issues.rs) define each regression's barriers and expected outcomes; do not infer an Engine defect from a selection label or timeout alone.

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
