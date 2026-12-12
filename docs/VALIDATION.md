# Validation and known limitations

## Safety and regression requirements

- Preserve account and scope isolation, durable identities, verified baselines and revision-bound conflict choices.
- Validate initial and incremental transfers, content updates, renames, moves, directory dependencies, conflicts and restart recovery in both directions.
- Confirm local deletion only from complete, readable in-scope evidence excluding surviving moves or renames; access loss and incomplete observations never prove absence. Permanent deletion is prohibited. Configured accounts default to deletion propagation with explicit per-deletion confirmation; low-level session entry points require their own trash authorization. Refuse effects without recoverable evidence or supported transport.
- Workspace Docs, Sheets, Slides, Drawings and Forms use scoped native references (0444); DOCX and PDF remain binary. HTML files and occupied destinations are preserved without format conversion. Remote shortcuts and unsupported native types are refused.
- Recovery must not blindly replay uncertain effects. Preserve both copies and durable evidence.
- GUI tests must cover account switching, stale callbacks, independent observation and verification, unknown progress, conflict choices and stopped workers. Idle is not a convergence audit.

## Acceptance requirements

- Verify recoverable trash across mounts, portal FUSE write roots, simultaneous real-account synchronization and screen-reader accessibility before claiming acceptance.
- Distinguish controlled tests, real-provider tests, installed application tests and manual visual acceptance.

## Commands

Run in the manifest GNOME SDK and Rust extension, never on the host. From the repository root, open the SDK shell below; its version and extension must match [the Devel manifest](../flatpak/com.rtosta.DriveSync.Devel.yml). Dependencies must already be cached; do not install or update components automatically.

```sh
flatpak run --command=sh \
  --filesystem="$PWD" --filesystem="$HOME/.cargo" \
  --env=CARGO_HOME="$HOME/.cargo" org.gnome.Sdk//50
export PATH=/usr/lib/sdk/rust-stable/bin:$PATH
cd /path/to/drivesync
```

For Rust changes, use the workspace checks required by [agent instructions](../AGENTS.md):

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --offline -- -D warnings
cargo test --workspace --offline
cargo doc --workspace --no-deps --document-private-items --offline
cargo test --workspace --doc --offline
```

Use the offline [Engine Test Harness](ENGINE_TEST_HARNESS.md) for controlled functional, recovery and public-contract regressions. Resolved named regressions are ordinary suite tests; a named selection is not additional acceptance evidence.

Use isolated fixtures and explicit consent for real-account tests. Record actual outcomes and ignored tests; do not infer acceptance from test counts.


Historical validation results are retained in Git. Run ignored GTestDBus lifecycle tests individually because sequential instances in one process can be flaky. Do not treat controlled tests as installed application or real-provider acceptance.

## Check selection

Choose checks for the changed behavior; command alternatives in the Harness guide are not a cumulative checklist.

| Change | Additional validation |
| --- | --- |
| Documentation only | Check local links/anchors, source references and `git diff --check`; no Rust build required. |
| Routine Engine behavior | Targeted regressions during implementation; regular Harness suite for consolidated Engine validation. |
| Refactor or public Engine contract | Complete Harness suite instead of separate regular and extended runs. |
| Concurrency, recovery or integration | Complete Harness suite with `--threads 1` and `--threads 8` to exercise both execution modes. |
| Harness runner, classification or process supervision | Python helper tests and compiled inventory validation; affected scenarios plus the applicable suite above. |
| Installed desktop, Portal or provider behavior | Applicable isolated SDK checks plus installed-app or authorized real-provider acceptance; record each separately. |

Run these inside the manifest SDK when applicable:

```sh
python3 -B -m unittest discover -s scripts/tests -p test_engine_harness.py
python3 -B scripts/engine-harness.py list
```

Do not repeat successful checks on unchanged code without a specific unresolved concern. Run `git diff --check` before committing.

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

The marker persists Document ID, relative path, scope and its private token. Portal markers
contain no transient inode and do not convert native bindings.
After the marker verifies the admitted path, Inventory can refresh device, inode, mount and
birth-time values without changing item rows, baselines, associations or completed-pass state.
After verified Portal admission, managed items also require guarded identity/content revalidation
from complete captures, including directories and native Workspace references. Identity-only
confirmations avoid global recaptures, and uniquely matched remount candidates do not create
duplicate conflicts. Native roots still require their original inode and birth-time checks. A
changed Document ID or relative path is refused.

For an authorized native URI, restoration first searches explicit Document Portal grants for
matching host-path metadata. When a grant exists, the Engine uses that portal path even if another
sandbox permission exposes the host path. Presentation and desktop integrations resolve the host
path separately. Production Flatpak permissions remain unchanged and do not include Home access.

Controlled tests cover changed portal inodes, guarded Inventory rebinding, native URI resolution
with an existing grant, and the identity coordinator. They do not replace the real `prepare` → OS
reboot → `resume` procedure or installed production-app convergence acceptance.

### Installed-application acceptance

The previously recorded `unavailable` / `cannot-confirm` result was superseded by successful
real-account convergence after an operating-system reboot with the installed production Flatpak
and desktop integrations restored. The existing Inventory, account configuration, remote
associations and file contents were preserved, without forcing initial synchronization or granting
Home access. No pending operations or conflicts remained; the user confirmed correct operation
without freezes.

This resolves the recorded reboot-restoration acceptance gap for that tested version. It does not
establish acceptance of later changes: repeat the installed-application procedure above when
restoration behavior changes, including managed on-demand placeholders. The isolated
Portal/Inventory fixture and process autostart alone remain insufficient evidence of real-account
convergence. Historical commands, package hashes, boot IDs and timings belong in Git, not in this
procedure.
