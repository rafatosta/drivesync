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
