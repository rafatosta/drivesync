# Accounts

## Purpose
Manage connected account identity, public metadata and secure credential association.

## Boundaries
Accounts owns local account registration and credential storage. Providers implement external authentication protocols and service APIs. Connection coordinates application-facing authentication and lifecycle. Accounts does not own synchronization decisions or implicitly own synchronization roots.

## Principles
Use stable provider identity rather than mutable email for account identification. Keep credentials separate from public metadata and never expose secrets to consumers. Preserve account isolation. Removal requires explicit authorization and must not delete user files or affect unrelated accounts.

Google credential generations bind tokens to the originating OAuth client in Secret Service. Refresh uses that client, never an unrelated bootstrap client. Authorization replacement verifies the same stable remote identity and preserves the internal account ID; changing the client requires a new refresh token. Failed replacement preserves the previous generation and synchronization data. Accounts created before client binding require reauthorization when no development bootstrap is available.

Implementation contracts and storage details belong in Rustdoc and tests.
