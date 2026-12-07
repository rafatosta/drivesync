# Setup and configuration

## Purpose
Configure authorized accounts and synchronization roots, and allow subsequent changes through preferences.

## Principles
Keep provisional choices separate from committed configuration. Validate account authorization and local and remote roots before saving a complete private record atomically. Configuration must not contain credentials. Failed validation or persistence must preserve existing configuration and allow correction.

Canceling provisional setup must not affect previously configured accounts. Completing setup persists configuration; synchronization lifecycle belongs to the Engine. Startup and root changes must preserve account isolation and prevent overlapping workers for the same account. Selecting an account changes presentation only.

Temporary authorization or root availability failures must not delete saved configuration or user files. Account removal and root changes must not imply destructive synchronization actions.

Implementation details and transaction contracts belong in Rustdoc and tests.

## Account synchronization preferences

Setup includes account preferences after folder selection and before final review. Setup and account preferences share the same controls and defaults, including on-demand files, synchronization direction and recoverable deletion policy. Completed choices are saved atomically with the account's roots; provisional choices never start synchronization.

Bidirectional synchronization and deletion propagation are enabled by default. Every proposed deletion requires explicit Yes/No confirmation by default. Trash is mandatory: neither preferences nor confirmation authorize permanent deletion or bypass evidence, scope and recovery checks. The application posts a notification and presents the affected account, destination and files before requesting consent. Dismissing a notification does not grant consent.
