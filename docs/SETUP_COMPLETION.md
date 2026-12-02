# Setup and configuration

## Purpose
Configure authorized accounts and synchronization roots, and allow subsequent changes through preferences.

## Principles
Keep provisional choices separate from committed configuration. Validate account authorization and local and remote roots before saving a complete private record atomically. Configuration must not contain credentials. Failed validation or persistence must preserve existing configuration and allow correction.

Canceling provisional setup must not affect previously configured accounts. Completing setup persists configuration; synchronization lifecycle belongs to the Engine. Startup and root changes must preserve account isolation and prevent overlapping workers for the same account. Selecting an account changes presentation only.

Temporary authorization or root availability failures must not delete saved configuration or user files. Account removal and root changes must not imply destructive synchronization actions.

Implementation details and transaction contracts belong in Rustdoc and tests.
