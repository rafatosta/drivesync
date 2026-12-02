# DriveSync documentation

## Current architecture

- [Engine](engine/README.md)
- [Observation sources](OBSERVATION_SOURCES.md)
- [Orchestrator and status](ORCHESTRATOR.md)
- [Public synchronization API](SYNCHRONIZATION_API.md)
- [Desktop integration](DESKTOP_INTEGRATION.md)
- [Synchronization dashboard](GUI_ARCHITECTURE.md)
- [Analyzer](ANALYZER.md)
- [Operations](OPERATIONS.md)
- [Inventory](INVENTORY.md)
- [Setup and configuration](SETUP_COMPLETION.md)
- [Validation and known limitations](VALIDATION.md)
- [Engine Test Harness](ENGINE_TEST_HARNESS.md)

The crate root reexports the Engine, lifecycle contracts and account-facing types.
Within `engine/src/`, [synchronization](../engine/src/synchronization/mod.rs)
owns the lifecycle contracts and presentation views. Consumers import the contracts
from `drivesync_engine` and the views from `drivesync_engine::sync_view`.
[Observability](../engine/src/observability/mod.rs) supplies shared activity identity,
correlation and performance instrumentation. Each emitting subsystem owns its
events and measurements. [Evidence](../engine/src/evidence.rs) supplies shared
equivalence and convergence predicates.

## Storage providers

The Google specialists live together in `engine/src/providers/google/` within the
Engine crate. The public Google client implements Drive v3, OAuth and OpenID Connect.
The Engine composes the private specialists at the boundaries that own their contracts.

The private [Google client](../engine/src/providers/google/client/mod.rs) is reexported
through `drivesync_engine::providers::google`. Its `resources/` modules group
Drive traits and forwarding implementations with their request options and response
types by resource family. Base file projections and identifiers live in `models.rs`.
Wire operations live in `reads.rs`, `mutations.rs`, `collaboration.rs` and
`conditional.rs`, sharing `transport.rs` and `errors.rs`. The `auth/` and
`transfers/` modules each own their protocol contracts and implementations.

Outside the client, `observation/`, `semantics.rs`, `workspace.rs` and
`folders.rs` interpret provider data for the Engine. Accounts compiles
`access.rs` and Operations compiles `execution/` inside their respective
privacy boundaries.

| Responsibility | Owner | Contract | Google implementation | Future limitations |
| --- | --- | --- | --- | --- |
| Session and authorization | Accounts and Connection | Account-scoped session, credential vault, account lease | Desktop OAuth, identity lookup and token renewal in the access adapter | Session handles still expose Google types. Another authentication flow requires a separate design. |
| Remote namespace and identity | Provider for lookup, Context for correlation | Folder browsing, remote ID, parent IDs and scoped observations | Drive queries by ID, ancestry and exact names | Equal names do not establish identity. Another namespace may require different destination checks. |
| Local content collection | Scanner | Root-bound ContentStrategy, incremental update and finish | SHA-256 from a single stream of bounded reads | Unsupported provider IDs cannot open a scanner. Descriptor stability, cache lifetime, progress and cancellation belong to Scanner. |
| Content evidence | Provider for format, Analyzer for decisions | Tagged Checksum, four comparison outcomes, size evidence | 64 hexadecimal SHA-256 digits for admission. Observation normalizes case. Eligible MD5-only revisions retain verified streaming derivation and version recheck. | Each decision retains its existing evidence threshold. Equal lengths alone cannot confirm equality. |
| Item classification and revisions | Provider | Functional item kind, revision validity and ordering | Drive MIME families and numeric versions | Pure interpreters apply to admitted Drive sessions. Persisted versions remain numeric. Opaque revisions need a different representation and may have no order. |
| Metadata, coverage and capabilities | Provider and Detectors | RemoteObserver, opaque cursor, coverage and Evidence | Snapshot and Changes adapters share capability mapping with execution. Missing fields remain uncollected. Observation distinguishes malformed numbers from absent values. | Execution readback has its own evidence and error rules. An absent listing entry alone cannot authorize removal. |
| Mutation and recovery | Operations for admission and journal, provider for transport | Operator, RemoteExecutor, receipts and persisted transfer reference | Reserved create IDs, strong conditional writes, resumable upload offsets, reconciliation and recoverable trash | Reserved IDs and session URIs are current recovery facts. Other providers must establish equivalent safety before admission. |
| Native representation | Provider for name and bytes, Operations for publication | Projected name, canonical link bytes and content verification | Read-only HTML links for supported Workspace MIME types | Shortcuts and unsupported native types retain their existing restrictions. |
| Integrity and convergence | Operations, Analyzer and Inventory | Verified staging, backups, conflict manifests, receipts, baseline transaction | Internal SHA-256 checks remain independent of the remote comparison strategy | A weaker service digest cannot replace an internal integrity check. |

The provider catalog supplies presentation metadata. Orchestrator retains worker lifecycle,
activity correlation and state publication. Analyzer compares consolidated evidence without I/O.
Inventory persists observations and revisions. Shared evidence predicates evaluate whether
those facts establish convergence.

### Future providers

OneDrive would require a QuickXorHash streaming implementation, a definition of its evidentiary
strength and explicit confirmation criteria for the supported representations. Dropbox would
require its block-based Content Hash calculation, opaque revision semantics and its own namespace
and representation rules. Neither algorithm or provider is implemented. Extending admission
requires selecting the appropriate pure interpreters as well as the scanner and transport
specialists. Existing Google recovery records must remain interpretable.

## Planning

- [Configuration proposal](engine/configuration/README.md) — not an implemented contract.

Historical implementation reports and prompts are retained in the [audited Git revision](https://github.com/rafatosta/drivesync/blob/07471f09e771233a8009dc09cc017f7489d249a3/docs/README.md). They are evidence, not current implementation instructions.
