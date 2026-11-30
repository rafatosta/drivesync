# Connection — account access exposed to the application

The application uses the `drivesync-engine` crate to open the account store, start or finish Google OAuth, list accounts, update a display name, disconnect an account explicitly, and browse remote folders. GTK never receives credential material or accesses Engine internals.

The connection layer composes the existing Accounts and Google Provider APIs. It owns the private Tokio executor, OAuth attempt lifecycle, cancellation, and the account removal guard. Accounts persist public metadata and credentials in their existing stores.

Signing out stops synchronization, cancels folder queries and pending reauthorization for the selected account, and waits for any in-flight mutation or credential write to settle before removing credentials. An unidentified sign-in still excludes removal because it can resolve to any saved account.

Folder setup and preferences remain application services. Remote folder selection uses the existing account-scoped Drive reads. These flows do not start background file synchronization.

A missing OAuth configuration prevents sign-in but does not reset or remove saved accounts. Closing setup preserves registered accounts; account removal requires the explicit confirmed sign-out action.

[Interfaces](INTERFACES.md) · [Tests](TESTS.md) · [Orientações](AGENTS.md)

The validated loopback callback displays an HTML page with a user-initiated return
link. The `drivesync://return` scheme (`drivesync-devel://return` in development)
only presents the existing application through GApplication command forwarding;
it carries no OAuth code, state or credentials. The page does not claim that
credential persistence has finished. Browser confirmation and window focus remain
under desktop control. Each desktop entry registers its own scheme and accepts a
URI argument with `%u`.
