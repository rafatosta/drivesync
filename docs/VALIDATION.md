# Validation and known limitations

## Safety and regression requirements

- Preserve account and scope isolation, durable identities, verified baselines and revision-bound conflict choices.
- Validate initial and incremental transfers, content updates, renames, moves, directory dependencies, conflicts and restart recovery in both directions.
- Never infer deletion from absence or access loss. Permanent deletion is prohibited. Trash propagation is opt-in per session and requires recoverable evidence; refuse unsupported transport.
- Workspace Docs, Sheets, Slides, Drawings and Forms use scoped native references (0444); DOCX and PDF remain binary. Only confirmed, byte-exact managed HTML is migrated through durable staged publication and recoverable trash. Occupied destinations and unassociated artifacts are preserved. Remote shortcuts and unsupported native types are refused.
- Recovery must not blindly replay uncertain effects. Preserve both copies and durable evidence.
- GUI tests must cover account switching, stale callbacks, independent observation and verification, unknown progress, conflict choices and stopped workers. Idle is not a convergence audit.

## Acceptance requirements

- Verify recoverable trash across mounts, portal FUSE write roots, simultaneous real-account synchronization and screen-reader accessibility before claiming acceptance.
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

Use the offline [Engine Test Harness](ENGINE_TEST_HARNESS.md) for controlled functional, recovery and public-contract regressions. Its known-issue reproductions are separate from passing-suite acceptance.

Use isolated fixtures and explicit consent for real-account tests. Record actual outcomes and ignored tests; do not infer acceptance from test counts.


Historical validation results are retained in Git. Run ignored GTestDBus lifecycle tests individually because sequential instances in one process can be flaky. Do not treat controlled tests as installed application or real-provider acceptance.

## Operating-system reboot regression

`connection::scope::tests::operating_system_reboot_preserves_admitted_inventory_scope`
uses persistent, isolated fixture directories and the kernel boot ID. Run the ignored test
with `DRIVESYNC_REBOOT_TEST_PHASE=prepare`, reboot the operating system, then run it with
`DRIVESYNC_REBOOT_TEST_PHASE=resume`. Resume refuses the same boot ID. An Engine restart,
new process, or new Flatpak sandbox is not sufficient.

Set `DRIVESYNC_REBOOT_TEST_DIRECTORY` to an existing writable test directory on a persistent
Document Portal grant, and `DRIVESYNC_REBOOT_TEST_STORAGE` to a new private persistent
application-storage directory. Keep both paths unchanged across boots. The test creates
`drivesync-os-reboot-root` exclusively, verifies persistent root admission, restores the
Inventory scope with its completed initial pass and checks preserved file contents. It
never resets fixtures or overwrites existing roots. Run the compiled SDK test binary inside
the production Flatpak sandbox to exercise its portal mount, forwarding these three variables.

After installing the candidate, also verify normal login autostart with the test account:
configuration and remote associations remain present; Detectors, Analyzer, Operations and
conflict queries become available; isolated local and remote changes converge. Inspect
session initialization failures on the diagnostic page. This installed-application acceptance
is separate from the scope fixture and requires an actual reboot; neither unit tests nor a
successful scope resume prove complete application convergence.

### Document Portal identity regression

The failure was reproduced at persistent root admission. `WriterLease` opened the authorized
`/run/flatpak/doc/<document-id>/<relative-path>` root, then `binding::verify` rejected it at
“Verify persistent root binding” because the saved `DocumentPortal` identity included the FUSE
inode. The portal Document ID and relative path were unchanged, but FUSE can allocate a new inode
when its mount is recreated. Inventory rebinding ran only after this check, so it could not repair
the rejection.

The marker now persists Document ID, relative path, scope and its private token. A legacy inode
field is read only for compatibility and native-to-portal migration; new portal markers omit it.
After the marker verifies the admitted path, Inventory can refresh device, inode, mount and
birth-time values without changing item rows, baselines, associations or completed-pass state.
Native roots still require their original inode and birth-time checks. A changed Document ID or
relative path is refused.

For an older saved native URI, restoration first searches explicit Document Portal grants for
matching host-path metadata. When a grant exists, the Engine uses that portal path even if another
sandbox permission exposes the host path. Presentation and desktop integrations resolve the host
path separately. Production Flatpak permissions remain unchanged and do not include Home access.

Controlled tests cover changed portal inodes, guarded Inventory rebinding, legacy URI resolution
with an existing grant, and the identity coordinator. They do not replace the real `prepare` → OS
reboot → `resume` procedure or installed production-app convergence acceptance.

### December 10, 2026 run

- `cargo fmt --all --check`, Clippy with `-D warnings`, workspace tests, Rustdoc and doctests passed.
  Workspace results: 719 application/Engine tests, 1 accounts integration test, 307 provider tests,
  and 1 doctest passed; 33 tests were ignored for their documented external requirements.
- The isolated Engine Harness `complete --threads 8` passed 180/180 scenarios on its rerun. One
  preceding run had a transient failure in the independent-account outage attention assertion; that
  scenario passed when rerun by itself and the complete Harness then passed.
- Production Flatpak commit `70abec014ef37340404f8b940f1898d730001b7c3b3fd2680b9016101d432efd`
  was installed with the manifest's existing permissions for the reboot run. `/run/flatpak/doc`
  was available inside the sandbox and `/run/host/home` was not exposed. Session autostart launched
  the application after reboot. After the final bounded-retry and error-classification changes,
  production Flatpak commit `f54bc36a4c4782ff1432dd22cabb6b213f37778520a215e9a33240d8b086517d`
  was rebuilt and installed with the same permissions.
- The isolated Document Portal reboot fixture passed `prepare` on boot ID
  `cbad4a9a-5ebe-48fa-8929-deda5a68158a` and `resume` on boot ID
  `37f88ad2-1bfd-4310-9bbe-f05a33ac3888`. The Portal grant and persistent Inventory fixture
  survived the actual OS reboot; root admission, completed-pass restoration and file bytes passed.
- The installed app's real account was still reported as `unavailable` with convergence
  `cannot-confirm` after startup, despite its saved portal root being present and writable in the
  sandbox. Its D-Bus snapshot continued reporting existing failures and pending work. This run
  therefore proves the isolated portal/Inventory reboot regression and automatic process startup,
  but does not prove account-level convergence. The correction is not yet considered definitive;
  investigate the installed account diagnostics and rerun full convergence acceptance before
  claiming completion.
