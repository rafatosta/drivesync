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
