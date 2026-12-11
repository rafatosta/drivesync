# DriveSync documentation

Start with the row matching the task; follow additional links only for a concrete question. Code is authoritative for implementation, Rustdoc for local contracts, and tests for executable expectations. Historical results belong in Git; future work belongs in issues.

## Read by task

| Task | Start here | Read further when needed |
| --- | --- | --- |
| Change synchronization decisions | [Analyzer](ANALYZER.md) | [Observation evidence](OBSERVATION_SOURCES.md), [admission](ORCHESTRATOR.md), [effects](OPERATIONS.md) |
| Change scheduling or recovery | [Orchestrator](ORCHESTRATOR.md) | [Operations](OPERATIONS.md), [durable evidence](INVENTORY.md) |
| Change local/remote observation | [Observation sources](OBSERVATION_SOURCES.md) | [Inventory](INVENTORY.md), [provider boundary](engine/providers/README.md) |
| Change GUI or setup | [GUI](GUI_ARCHITECTURE.md), [setup](SETUP_COMPLETION.md) | [Public Engine views](SYNCHRONIZATION_API.md) |
| Consume Engine state | [Public synchronization views](SYNCHRONIZATION_API.md) | [Desktop D-Bus contract](DESKTOP_INTEGRATION.md) for external consumers |
| Integrate a file manager or status indicator | [Desktop integration](DESKTOP_INTEGRATION.md) | [File activation](FILE_ACTIVATION.md) for opening and native references |
| Run tests or add a scenario | [Validation](VALIDATION.md), [Harness guide](ENGINE_TEST_HARNESS.md) | [Harness design](ENGINE_HARNESS_DESIGN.md) for infrastructure changes |
| Investigate a Harness failure | [Harness diagnostics](ENGINE_HARNESS_DIAGNOSTICS.md) | [Harness design](ENGINE_HARNESS_DESIGN.md) for isolation, ordering and invariants |
| Diagnose startup after OS reboot | [Reboot acceptance](VALIDATION.md#operating-system-reboot-regression) | [Setup](SETUP_COMPLETION.md), [Inventory](INVENTORY.md) |
| Change account/authentication APIs | [Accounts](engine/accounts/README.md), [Connection](engine/connection/README.md) | [Google provider](engine/providers/google/README.md) |

## Boundaries

[Engine overview](engine/README.md) introduces ownership boundaries. Google Drive is the supported provider. Additional providers require explicit evidence, identity, revision, representation and recovery semantics; unsupported providers must not fall back to Google.

General repository rules live in [AGENTS.md](../AGENTS.md). Common environment and validation commands live in [Validation](VALIDATION.md); the Harness guide documents scenario selection and runner-specific options. Read large references by heading instead of loading the entire documentation set.
