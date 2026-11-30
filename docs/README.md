# DriveSync documentation

## Current architecture

- [Engine](engine/README.md)
- [Observation sources](OBSERVATION_SOURCES.md)
- [Orchestrator and status](ORCHESTRATOR.md)
- [Public synchronization API](SYNCHRONIZATION_API.md)
- [Synchronization dashboard](GUI_ARCHITECTURE.md)
- [Analyzer](ANALYZER.md)
- [Operations](OPERATIONS.md)
- [Inventory](INVENTORY.md)
- [Setup and configuration](SETUP_COMPLETION.md)
- [Validation and known limitations](VALIDATION.md)

## Storage providers

The Google specialists live together in `engine/src/providers/google/` within the
Engine crate. The public Google client implements Drive v3, OAuth and OpenID Connect.
The Engine composes the private specialists at the boundaries that own their contracts.

| Specialist | Composition and ownership |
| --- | --- |
| `access.rs` | `AccountsConfig::with_google` selects the adapter for identity lookup and token renewal. Accounts compiles it against its private credential envelope and retains the vault and account lifecycle. |
| `folders.rs` | The Engine folder methods pass the selected account session to the Drive queries. Connection retains the account lease and cancellation. |
| `observation/` | Detectors registers the Google implementation of its remote observation contract and routes its evidence and activity. |
| `execution/` | Operations selects the executor for the account provider and owns preconditions, the filesystem and the journal. |
| `workspace.rs` | Projection policy and execution use the same HTML renderer for Workspace shortcuts. |

The provider catalog supplies presentation metadata. Worker lifecycle, activity consolidation
and state publication remain in Orchestrator.

### Deferred provider semantics

Account authorization and session handles still carry Google-specific types. MIME
classification, version evidence, comparable checksums and Workspace projection equivalence
remain part of the existing synchronization contracts. Revisit these together with
provider capabilities and local reference formats when defining another provider.

## Planning

- [Configuration proposal](engine/configuration/README.md) — not an implemented contract.

Historical implementation reports and prompts are retained in the [audited Git revision](https://github.com/rafatosta/drivesync/blob/07471f09e771233a8009dc09cc017f7489d249a3/docs/README.md). They are evidence, not current implementation instructions.
