# Contributing to DriveSync

Contributions are welcome through bug reports, usability feedback, translations,
documentation and code changes. DriveSync is an experimental Alpha; use a dedicated
test folder and keep important files backed up when testing synchronization.

## Report a problem or suggest a change

Open an [issue](https://github.com/drivesync-org/drivesync/issues) with your Linux
distribution, desktop environment, DriveSync version and source revision from
**About**, reproduction steps and expected versus actual behavior. Include relevant
error messages, but omit credentials, tokens, private files and sensitive paths.
For substantial behavior or architecture changes, explain the proposal in an issue
before starting implementation.

## Documentation, translations and code

Keep changes focused and explain the user-visible result. Translations live in
`po/`; documentation lives in `docs/`. Follow existing conventions and use English
for code comments and commit messages. See [repository rules](AGENTS.md) for
implementation and safety constraints.

Start with the [development guide](docs/DEVELOPMENT.md) for local builds and the
[documentation index](docs/README.md) for the relevant subsystem. Run the checks
appropriate to your changes using [Validation](docs/VALIDATION.md). In a pull
request, describe the problem, the change, tests performed and any unverified
behavior. SDK tests alone do not establish real Google Drive or desktop integration.

## Build an external integration

Third-party applications and extensions can communicate with DriveSync through
its **public D-Bus API on the user session bus**. Read the
[D-Bus contract](docs/DESKTOP_INTEGRATION.md) for the production and Devel bus
names, Desktop1 snapshots, Files1 methods/signals, version checks, privacy and
service lifecycle. Consumers do not need access to internal Rust modules or the
database. New consumers can live in independent repositories; modifying DriveSync
is not required to consume the existing API.
