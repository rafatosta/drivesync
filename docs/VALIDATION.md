# Validation and known limitations

## Safety and regression requirements

- Preserve account and scope isolation, durable identities, verified baselines and revision-bound conflict choices.
- Validate initial and incremental transfers, content updates, renames, moves, directory dependencies, conflicts and restart recovery in both directions.
- Never infer deletion from absence or access loss. Permanent deletion is prohibited. Trash propagation is opt-in per session and requires recoverable evidence; refuse unsupported transport.
- Workspace Docs, Sheets, Slides, Drawings and Forms use read-only HTML links (0444); DOCX and PDF remain binary. Do not silently migrate old desktop projections or overwrite occupied destinations. Remote shortcuts and unsupported native types are refused.
- Recovery must not blindly replay uncertain effects. Preserve both copies and durable evidence.
- GUI tests must cover account switching, stale callbacks, independent observation and verification, unknown progress, conflict choices and stopped workers. Idle is not a convergence audit.

## Known acceptance limits at 07471f0

- Default Flatpak trash transport can refuse cross-mount moves. Same-mount sibling trash was exercised; the reserved in-root alternative was not accepted with a real account.
- Portal FUSE write roots, simultaneous real-account synchronization and screen-reader validation remain acceptance gaps.
- Historical installed tests used isolated scopes and do not establish unrestricted release readiness. Latest telemetry commit did not revalidate installed Flatpak or live Drive.
- Distinguish controlled tests, real-provider tests, installed application tests and manual visual acceptance.

## Commands

Run in the manifest GNOME SDK and Rust extension, never on the host:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --offline -- -D warnings
cargo test --workspace --offline
cargo doc --workspace --no-deps --document-private-items --offline
cargo test --workspace --doc --offline
```

Use isolated fixtures and explicit consent for real-account tests. Record actual outcomes and ignored tests; do not infer acceptance from test counts.

## Autonomous convergence audit (2026-12-01)

The baseline at `5146cc3` and the implementation were exercised in GNOME SDK 50 with the
manifest Rust extension, offline. Final `fmt --check`, workspace Clippy with warnings denied,
workspace tests, private-item rustdoc and doctests passed. The workspace run reported 810
passing tests including doctests, zero failures and 46 ignored tests.

Seven added deterministic tests use notifications and admission guards, real Detector Context
and Inventory, and controlled operation receipts. They cover autonomous empty-root confirmation
without consumers, overlapping explicit/automatic requests, later explicit verification,
queued work priority, an operation and an assisted-write lease waiting for a running audit,
horizon changes, stop, independent accounts, completed-round/coverage/recovery barriers,
Inventory contention without a retry loop, and inconclusive evidence. The existing simulated
Drive download integration now waits for autonomous proof instead of repeatedly requesting
it; its fresh/stale public projection and changes-cursor assertions remain enabled. Existing
transfer, recovery, conflict and session-lifecycle regressions also pass. This is not a claim
that every requested interleaving or all 43 consumer/functional cases have independent tests.
In particular, the assisted-write concurrency test exercises the actual gate and Inventory
lease; end-to-end concurrent user conflict resolution still needs live acceptance.

On an isolated Broadway display, `public_dashboard_two_profiles` passed. The copied-roster
selection fixture passed 32 select/deselect cycles (about 0.64 ms), but its read-only Google
root probe returned `Accounts(CredentialMissing)` for `rtosta.coc@gmail.com`. No live
synchronization was claimed. `com.rtosta.DriveSync.Devel` was not installed. The card visual
fixture failed its fixed-height assertion (180 versus 178 pixels) on both the baseline and
current code under Broadway. The unchanged layout was not redesigned to hide this preexisting
backend-specific acceptance failure. Installed window close/reopen and real-provider
multi-account throughput remain unvalidated.

Five process-isolated debug runs of the same simulated download integration were compared
against `5146cc3`, outside compilation, in the same SDK. The baseline drove explicit checks;
the implementation waited for autonomous confirmation. Median elapsed time was 224.65 ms
before and 219.18 ms after; median process CPU was 38.21 ms and 31.89 ms. Maximum observed
RSS was 34,444 KiB and 34,888 KiB. One additional instrumented implementation run performed
one audit taking 0.336 ms. Two overlapping explicit requests shared one automatic execution
in the deterministic test; a later request produced a second execution. The baseline audit
count, admission-wait distributions, large-tree costs and multi-account throughput were not
measured. These small debug fixtures are indicative only and do not establish absence of
performance impact or a statistically significant improvement.

The original functional audit algorithm and Inventory schema were not changed. Failure or
inconclusive evidence is attempted once per unchanged horizon; external contention requires
new functional evidence, capture invalidation/restoration or an explicit request to retry.
There is no periodic audit or additional provider scan. The diagnostics-only installed GUI
helper also reads published convergence rather than requesting audits.

## Desktop integration lifecycle fixes (2026-12-01)

Audited `a261dab`'s D-Bus adapter and confirmed four lifecycle defects: the object was
exported before `RequestName` completed with no guard releasing it on failure, timeout,
refusal or cancellation; losing the well-known name stopped snapshot updates instead of
unregistering the object, leaving it reachable through the connection's unique name;
`Drop for DbusService` called `ReleaseName` with `call_sync` and a 1 s timeout on the
calling thread; and the initial snapshot could be stale because metadata lookups during
roster changes were awaited before republishing the Engine's own functional state.

Fixes: a `RegistrationGuard` now owns the exported object and name request until
acquisition is confirmed, releasing both on any failure path, including cancellation
after the bus processed `RequestName` but before the reply was read; a definitive refusal
(name already owned) never triggers a release request for a connection that never held
it. Losing the name unregisters the object and cancels the signal subscription
immediately; the production connection is private to the adapter, so losing the name also
closes that connection, denying access through its unique name. Privacy application was
split from bus availability: disabling detail sharing updates the in-memory snapshot
unconditionally and publishes only when the service is available. Shutdown — Drop,
explicit `shutdown()`, or name loss — never performs a blocking D-Bus call; it releases
local resources synchronously and requests name release or connection close through GIO's
non-blocking APIs, and is idempotent. The Engine subscription is reconciled against its
newest value right after acquisition and functional state is always published before an
asynchronous metadata refresh completes; metadata requests are sequenced so a stale reply
can never resurrect a removed account or override a newer privacy or Engine state.

In GNOME SDK 50 with the manifest Rust extension, offline, `cargo fmt --check`, workspace
Clippy with warnings denied, `cargo test --workspace`, private-item `cargo doc` and
`cargo test --workspace --doc` all passed: 827 tests passed (52 ignored) including
doctests, zero failures. Six new ignored tests exercise registration and acquisition,
name-loss unregistration, idempotent and non-blocking shutdown, and cancellation during
initialization using `GTestDBus` and independent connections; each passes individually.
Running multiple `GTestDBus` instances sequentially in one process is flaky due to GIO's
shared worker-thread state across instances, a pre-existing limitation of that test
utility unrelated to the adapter's logic; these tests must be run one at a time (for
example `cargo test <test name> -- --ignored`), consistent with running D-Bus and
lifecycle ignored tests separately. The engine, the Orchestrator, the Inventory, the
providers, the autonomous audit, the D-Bus XML contract and the GNOME extension were not
modified.

## Desktop integration follow-up to the `4498415` audit

In GNOME SDK 50 with the manifest Rust extension, formatting, workspace Clippy with
warnings denied, workspace tests, private-item documentation and workspace doctests
all passed offline. The workspace test run reported 834 passed and 54 ignored, including
its doctest. The separate doctest command passed the same doctest.

The metadata tests count calls at the adapter's query boundary. Persistent error, empty
response and partial response each produced one automatic query across 100 publications
of the same account set. An explicit probe could recover after that attempt. A later
account addition enabled another task, whose first query and one coalesced complement
brought the total to three. Error or no progress during a roster change still stopped
after one query. Shutdown aborted a pending query, and the sequence and roster checks
continued to reject stale or removed-account metadata.

Eight desktop integration `GTestDBus` cases passed in eight independent test processes.
The two startup cases cover reconciliation before requesting the name and after its
acquisition, the first property read from an independent connection, a privacy change
during initialization, and cancellation while registration is in progress. The remaining
cases exercise the existing property, signal, name ownership and shutdown guarantees.
The asynchronous name acquisition window is documented in
[Desktop integration](DESKTOP_INTEGRATION.md#publication-and-lifecycle).

## Historical evidence

- [FUNCTIONAL_CORRECTION_STAGE_0.md](https://github.com/rafatosta/drivesync/blob/07471f09e771233a8009dc09cc017f7489d249a3/docs/FUNCTIONAL_CORRECTION_STAGE_0.md)
- [FUNCTIONAL_CORRECTION_STAGE_1.md](https://github.com/rafatosta/drivesync/blob/07471f09e771233a8009dc09cc017f7489d249a3/docs/FUNCTIONAL_CORRECTION_STAGE_1.md)
- [FUNCTIONAL_CORRECTION_STAGE_2.md](https://github.com/rafatosta/drivesync/blob/07471f09e771233a8009dc09cc017f7489d249a3/docs/FUNCTIONAL_CORRECTION_STAGE_2.md)
- [FUNCTIONAL_CORRECTION_STAGE_3.md](https://github.com/rafatosta/drivesync/blob/07471f09e771233a8009dc09cc017f7489d249a3/docs/FUNCTIONAL_CORRECTION_STAGE_3.md)
- [FUNCTIONAL_CORRECTION_STAGE_4.md](https://github.com/rafatosta/drivesync/blob/07471f09e771233a8009dc09cc017f7489d249a3/docs/FUNCTIONAL_CORRECTION_STAGE_4.md)
- [FUNCTIONAL_CORRECTION_STAGE_5.md](https://github.com/rafatosta/drivesync/blob/07471f09e771233a8009dc09cc017f7489d249a3/docs/FUNCTIONAL_CORRECTION_STAGE_5.md)
- [FUNCTIONAL_CORRECTION_STAGE_6.md](https://github.com/rafatosta/drivesync/blob/07471f09e771233a8009dc09cc017f7489d249a3/docs/FUNCTIONAL_CORRECTION_STAGE_6.md)
- [FUNCTIONAL_CORRECTION_STAGE_7.md](https://github.com/rafatosta/drivesync/blob/07471f09e771233a8009dc09cc017f7489d249a3/docs/FUNCTIONAL_CORRECTION_STAGE_7.md)
- [FUNCTIONAL_CORRECTION_STAGE_8.md](https://github.com/rafatosta/drivesync/blob/07471f09e771233a8009dc09cc017f7489d249a3/docs/FUNCTIONAL_CORRECTION_STAGE_8.md)
- [FUNCTIONAL_CORRECTION_STAGE_9.md](https://github.com/rafatosta/drivesync/blob/07471f09e771233a8009dc09cc017f7489d249a3/docs/FUNCTIONAL_CORRECTION_STAGE_9.md)
- [FUNCTIONAL_CORRECTION_STAGE_10.md](https://github.com/rafatosta/drivesync/blob/07471f09e771233a8009dc09cc017f7489d249a3/docs/FUNCTIONAL_CORRECTION_STAGE_10.md)
- [FUNCTIONAL_CORRECTION_STAGE_11.md](https://github.com/rafatosta/drivesync/blob/07471f09e771233a8009dc09cc017f7489d249a3/docs/FUNCTIONAL_CORRECTION_STAGE_11.md)
- [FUNCTIONAL_CORRECTION_STAGE_12.md](https://github.com/rafatosta/drivesync/blob/07471f09e771233a8009dc09cc017f7489d249a3/docs/FUNCTIONAL_CORRECTION_STAGE_12.md)
- [DRIVESYNC_ETAPA_12_ATIVIDADE_10.md](https://github.com/rafatosta/drivesync/blob/07471f09e771233a8009dc09cc017f7489d249a3/docs/DRIVESYNC_ETAPA_12_ATIVIDADE_10.md)
- [DRIVESYNC_ETAPA_12_ATIVIDADE_11.md](https://github.com/rafatosta/drivesync/blob/07471f09e771233a8009dc09cc017f7489d249a3/docs/DRIVESYNC_ETAPA_12_ATIVIDADE_11.md)
- [DRIVESYNC_ETAPA_12_ATIVIDADE_12.md](https://github.com/rafatosta/drivesync/blob/07471f09e771233a8009dc09cc017f7489d249a3/docs/DRIVESYNC_ETAPA_12_ATIVIDADE_12.md)
- [DRIVESYNC_ETAPA_12_ATIVIDADE_13.md](https://github.com/rafatosta/drivesync/blob/07471f09e771233a8009dc09cc017f7489d249a3/docs/DRIVESYNC_ETAPA_12_ATIVIDADE_13.md)
- [DRIVESYNC_ETAPA_12_ATIVIDADE_14.md](https://github.com/rafatosta/drivesync/blob/07471f09e771233a8009dc09cc017f7489d249a3/docs/DRIVESYNC_ETAPA_12_ATIVIDADE_14.md)
- [DRIVESYNC_ETAPA_12_GUI_VALIDACAO_INCREMENTAL.md](https://github.com/rafatosta/drivesync/blob/07471f09e771233a8009dc09cc017f7489d249a3/docs/DRIVESYNC_ETAPA_12_GUI_VALIDACAO_INCREMENTAL.md)
- [engine/REAL_ACCOUNT_VALIDATION.md](https://github.com/rafatosta/drivesync/blob/07471f09e771233a8009dc09cc017f7489d249a3/docs/engine/REAL_ACCOUNT_VALIDATION.md)
