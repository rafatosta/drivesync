# Accounts

## Purpose
Manage connected account identity, public metadata and secure credential association.

## Boundaries
Accounts owns local account registration and credential storage. Providers implement external authentication protocols and service APIs. Connection coordinates application-facing authentication and lifecycle. Accounts does not own synchronization decisions or implicitly own synchronization roots.

## Principles
Use stable provider identity rather than mutable email for account identification. Keep credentials separate from public metadata and never expose secrets to consumers. Preserve account isolation. Removal requires explicit authorization and must not delete user files or affect unrelated accounts.

Implementation contracts and storage details belong in Rustdoc and tests.
