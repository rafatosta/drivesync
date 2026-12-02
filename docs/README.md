# DriveSync documentation

Architecture describes stable responsibilities and principles. Rustdoc and source code describe implementation contracts; tests establish expected behavior. Historical changes and validation results belong in Git.

## Architecture
- [Engine](engine/README.md)
- [Observation sources](OBSERVATION_SOURCES.md)
- [Orchestrator](ORCHESTRATOR.md)
- [Analyzer](ANALYZER.md)
- [Operations](OPERATIONS.md)
- [Inventory](INVENTORY.md)
- [GUI](GUI_ARCHITECTURE.md)
- [Setup and configuration](SETUP_COMPLETION.md)

## Consumer contracts and development
- [Public synchronization views](SYNCHRONIZATION_API.md)
- [Desktop integration](DESKTOP_INTEGRATION.md)
- [Validation and known limitations](VALIDATION.md)

Google Drive is the supported provider. Additional providers require explicit evidence, identity, revision, representation and recovery semantics; unsupported providers must not fall back to Google.

## Planning
- [Configuration proposal](engine/configuration/README.md) — not an implemented contract.
