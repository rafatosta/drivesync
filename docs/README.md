# DriveSync documentation

For a short overview and features, start with the [main README](../README.md).
For installation, account setup and everyday use, see the [user guide](USER_GUIDE.md).
For contributions, see [Contributing](../CONTRIBUTING.md).

## Start here

| Goal | Documentation |
| --- | --- |
| Install, update or configure DriveSync | [Installation and user guide](USER_GUIDE.md) |
| Build or package DriveSync; prepare a release | [Development and packaging](DEVELOPMENT.md) |
| Create a third-party application or extension | [Public D-Bus API](DESKTOP_INTEGRATION.md): bus names, objects, versioning, properties, methods, signals and privacy |
| Understand or change DriveSync internals | Use the task table below and the [Engine overview](engine/README.md) |

The public D-Bus API is available to external processes on the user session bus
while DriveSync is running. It is distinct from the internal Rust Engine views in
[SYNCHRONIZATION_API.md](SYNCHRONIZATION_API.md). Third-party clients should use
Desktop1 for overall/account status and Files1 for shared file-manager information
and account navigation.

Code is authoritative for implementation, Rustdoc for local contracts, and tests
for executable expectations. Historical results belong in Git; future work belongs
in issues.

## Read by task

| Task | Start here | Read further when needed |
| --- | --- | --- |
| Change synchronization decisions | [Analyzer](ANALYZER.md) | [Observation evidence](OBSERVATION_SOURCES.md), [admission](ORCHESTRATOR.md), [effects](OPERATIONS.md) |
| Change scheduling or recovery | [Orchestrator](ORCHESTRATOR.md) | [Operations](OPERATIONS.md), [durable evidence](INVENTORY.md) |
| Change local/remote observation | [Observation sources](OBSERVATION_SOURCES.md) | [Inventory](INVENTORY.md), [provider boundary](engine/providers/README.md) |
| Change GUI or setup | [GUI](GUI_ARCHITECTURE.md), [setup](SETUP_COMPLETION.md) | [Public Engine views](SYNCHRONIZATION_API.md) |
| Consume Engine state inside DriveSync | [Public synchronization views](SYNCHRONIZATION_API.md) | [Desktop D-Bus contract](DESKTOP_INTEGRATION.md) for external consumers |
| Integrate a third-party application, file manager or status indicator | [Public D-Bus API](DESKTOP_INTEGRATION.md) | [File activation](FILE_ACTIVATION.md) for opening and native references |
| Run tests or add a scenario | [Validation](VALIDATION.md), [Harness guide](ENGINE_TEST_HARNESS.md) | [Harness design](ENGINE_HARNESS_DESIGN.md) for infrastructure changes |
| Investigate a Harness failure | [Harness diagnostics](ENGINE_HARNESS_DIAGNOSTICS.md) | [Harness design](ENGINE_HARNESS_DESIGN.md) for isolation, ordering and invariants |
| Diagnose startup after OS reboot | [Reboot acceptance](VALIDATION.md#operating-system-reboot-regression) | [Setup](SETUP_COMPLETION.md), [Inventory](INVENTORY.md) |
| Change account/authentication APIs | [Accounts](engine/accounts/README.md), [Connection](engine/connection/README.md) | [Google provider](engine/providers/google/README.md) |

## Boundaries

[Engine overview](engine/README.md) introduces ownership boundaries. Google Drive is the supported provider. Additional providers require explicit evidence, identity, revision, representation and recovery semantics; unsupported providers must not fall back to Google.

General repository rules live in [AGENTS.md](../AGENTS.md). Common environment and validation commands live in [Validation](VALIDATION.md); the Harness guide documents scenario selection and runner-specific options. Read large references by heading instead of loading the entire documentation set.
