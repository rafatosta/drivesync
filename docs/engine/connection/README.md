# Connection — account access exposed to the application

The application uses the `drivesync-engine` crate to open the account store, start or finish Google OAuth, list accounts, update a display name, disconnect an account explicitly, and browse remote folders. GTK never receives credential material or accesses Engine internals.

The connection layer composes the existing Accounts and Google Provider APIs. It owns the private Tokio executor, OAuth attempt lifecycle, cancellation, and the account removal guard. Accounts persist public metadata and credentials in their existing stores.

Signing out stops synchronization, cancels folder queries and pending reauthorization for the selected account, and waits for any in-flight mutation or credential write to settle before removing credentials. An unidentified sign-in still excludes removal because it can resolve to any saved account.

Folder setup and preferences remain application services. Remote folder selection uses the existing account-scoped Drive reads. These flows do not start background file synchronization.

Production sign-in imports a user-selected Desktop JSON and immediately prepares browser authorization. Each attempt retains its own OAuth client; reauthorization can reuse the account's secure client binding. Only development startup supplies a shared local bootstrap configuration. Missing credentials prompt personal provisioning or import without resetting saved accounts. Closing setup preserves registered accounts; account removal requires the explicit confirmed sign-out action.


The validated loopback callback displays an HTML page with a user-initiated return
link. The `drivesync://return` scheme (`drivesync-devel://return` in development)
presents the existing authentication window through native D-Bus Open activation;
GtkApplication applies the desktop activation context synchronously. The URI
carries no OAuth code, state or credentials. The page does not claim that
credential persistence has finished. Browser confirmation and window focus remain
under desktop control. Each desktop entry registers its own scheme, enables D-Bus
activation with its matching service, and accepts URI arguments with `%U`.
Command-line startup and managed-file activation remain supported.
