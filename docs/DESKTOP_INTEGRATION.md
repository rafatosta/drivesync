# Public D-Bus API and desktop integration

This is the API reference for **third-party applications and extensions** communicating
with DriveSync over D-Bus. No access to DriveSync's database, account storage or
internal Rust crates is required. Desktop1 provides read-only synchronization
snapshots; Files1 provides shared roots, file states and account navigation actions.
This API does not expose general synchronization controls or provider credentials.

Start with [Bus contract](#bus-contract), then [Snapshot model](#snapshot-model)
for status consumers or [Files1](#files1-managed-synchronization-roots) for file-manager
consumers. [Privacy](#privacy), [Publication and lifecycle](#publication-and-lifecycle)
and [Inspecting the interface](#inspecting-the-interface) apply to external clients.

DriveSync publishes a read-only, versioned view of its synchronization state on the
user session bus. The API lets desktop components such as a GNOME Shell extension show
whether accounts are synchronized, what is currently happening and whether attention is
needed without linking to DriveSync's Rust crates or reading its files.

The adapter is an application-layer consumer of the [public synchronization views](SYNCHRONIZATION_API.md).
It subscribes once to `Engine::subscribe_synchronization_view()`, projects the latest
immutable sample and publishes semantic changes. It does not start workers, request audits,
query providers or read Inventory.

For file opening and installed-desktop acceptance, read [file activation](FILE_ACTIVATION.md).

## Bus contract

| Item | Value |
| --- | --- |
| Production bus name | `com.rtosta.DriveSync.Desktop` |
| Devel bus name | `com.rtosta.DriveSync.Devel.Desktop` |
| Object path | `/com/rtosta/DriveSync/Desktop` |
| Interface | `com.rtosta.DriveSync.Desktop1` |
| API version | `0` |
| Transport | User session bus only |

The bus name is the native application identity plus `.Desktop`. The object path and
interface are shared by both profiles. The interface has no separate D-Bus activation service or
second process; application login autostart is configured independently. Consumers see the interface only while DriveSync is running.

The Desktop1 interface exposes two standard read-only properties. It defines no methods and no
private signals. `org.freedesktop.DBus.Properties` and
`org.freedesktop.DBus.Introspectable` are provided by GDBus.

The executable embeds the canonical [Desktop1 XML](../src/services/desktop_integration/interface.xml). [Files1 XML](../src/services/desktop_integration/files.xml) defines the separate file-manager interface. Consult these definitions for exact wire signatures; the semantics below are part of the consumer contract.

`ApiVersion` is the unsigned integer `0`. A consumer must check it before interpreting
`Snapshot`. A future incompatible value model must use a new interface version.

`Snapshot` is a dictionary of string keys to variants. Every publication is complete; a
consumer replaces its previous snapshot instead of merging fields. Missing optional keys
mean "not available or not shared", never zero or false unless the field itself says so.

## Snapshot model

### Top level

| Key | Type | Meaning |
| --- | --- | --- |
| `revision` | `t` | Monotonic publication revision for this process lifetime. Increases only when semantic content changes. |
| `updated_at_ms` | `t` | Publication time in milliseconds since the Unix epoch. |
| `state` | `s` | Engine-wide summary classification. |
| `health` | `s` | Functional health, shared with the Home card. |
| `progress` | `s` | Engine-wide progress coverage. |
| `accounts` | `aa{sv}` | Every account known to the Engine, ordered by opaque account ID. |
| `active_accounts` | `u` | Engine counter: accounts with a started lifecycle (starting, active or stopping). |
| `working_accounts` | `u` | Engine counter: active accounts currently working. |
| `waiting_accounts` | `u` | Engine counter: active accounts currently waiting. |
| `attention_accounts` | `u` | Engine counter: accounts needing attention or unavailable. |
| `conflict_count` | `u` | Engine-wide conflict count. |
| `details_shared` | `b` | Whether item names and account labels are currently included. |
| `featured` | `a{sv}` | Optional Engine-selected action for the whole Engine. |

The counters and `featured` are copied from the Engine. The adapter does not add, subtract
or reclassify accounts.

### Account

| Key | Type | Meaning |
| --- | --- | --- |
| `id` | `s` | Opaque random account identifier. It is not an email address or provider user ID. |
| `label` | `s` | Optional local display name. Present only when details are shared. |
| `provider` | `s` | Optional provider kind such as `google`. Not a user identity. |
| `configured` | `b` | Whether the account currently has a configured synchronization root. |
| `state` | `s` | Account summary classification. |
| `health` | `s` | Functional health, shared with the Home account indicator. |
| `convergence` | `s` | Engine convergence classification. |
| `featured` | `a{sv}` | Optional Engine-selected action for this account. |
| `actions` | `aa{sv}` | Current actions published by this account. |
| `attention` | `a{sv}` | Account attention counters and flags. |

An account without a configured root and without a started lifecycle is reported as
`unconfigured`. A disconnected or unavailable account keeps its Engine summary, typically
`unavailable`. The account remains in `accounts` while the Engine knows it, even when it
has no running scope.

### Action

| Key | Type | Meaning |
| --- | --- | --- |
| `id` | `s` | Opaque process-local action identity derived from `ActivityKey`. |
| `kind` | `s` | Action kind key, for example `sync.download`. |
| `direction` | `s` | Optional `to-local` or `to-remote`. |
| `file_name` | `s` | Optional single file-name component. Present only when details are shared. |
| `state` | `s` | `running`, `waiting`, or a terminal outcome. |
| `current_step` | `a{sv}` | Optional deepest current step selected by the Engine. |
| `progress` | `a{sv}` | Action progress. It is often indeterminate even when a step is measurable. |

Action identities are not stable across DriveSync restarts. A consumer must treat them as
opaque strings and match them only within one snapshot stream.

### Step

| Key | Type | Meaning |
| --- | --- | --- |
| `id` | `s` | Opaque action identity plus the phase transition. |
| `kind` | `s` | Step kind key, for example `step.transfer`. |
| `state` | `s` | `running`, `waiting`, or a terminal outcome. |
| `progress` | `a{sv}` | Step progress. Transfer steps can include a measured rate. |

`current_step` is the Engine's deepest current stage. Sibling steps remain visible through
the Engine's own `steps` collection only in the Rust view; this version publishes the
selected current step and the action progress.

### Progress

| Key | Type | Meaning |
| --- | --- | --- |
| `kind` | `s` | Coverage: `unavailable`, `indeterminate`, `partial` or `determined`. |
| `unit` | `s` | Optional Engine unit key. |
| `completed` | `t` | Optional processed quantity in `unit`. |
| `total` | `t` | Optional total quantity in `unit`. |
| `bytes_per_second` | `t` | Optional measured transfer rate for the current step. |

The adapter publishes the Engine's primary quantity and coverage. It never invents a
percentage, combines different units or converts a partial measurement into a total.

### Attention

| Key | Type | Meaning |
| --- | --- | --- |
| `conflicts` | `u` | Conflict count. |
| `failures` | `u` | Failure count. |
| `pending` | `u` | Pending item count. |
| `intervention` | `b` | Whether the Engine requires user intervention. |
| `unconfirmed_effects` | `b` | Whether an effect could not be confirmed. |

## Stable value names

Consumers must ignore unknown values instead of failing. New Engine variants can appear
in a future release without changing the interface version.

### Summary and account state

| Engine classification | External value |
| --- | --- |
| `NotStarted` | `unconfigured` |
| `Starting` | `initializing` |
| `Synchronizing` | `syncing` |
| `Checking` | `checking` |
| `Waiting` | `waiting` |
| `NeedsAttention` | `attention` |
| `Synchronized` | `synced` |
| `Unverified` | `unverified` |
| `Stopping` | `stopped` |
| `Stopped` | `stopped` |
| `Unavailable` | `unavailable` |

### Functional health

`health` is `healthy`, `checking`, `pending`, or `needs-attention`. `checking` indicates an initializing session or verification without a successful audit yet, with no reported problem requiring intervention. It uses the same classification as the Home view, independently of routine activity and current convergence. Older producers may omit this additive field; consumers must treat missing or unknown values as unavailable, not as healthy or failed. Audit evidence remains private.

### Convergence

| Engine convergence | External value |
| --- | --- |
| `Unverified` | `unverified` |
| `Checking` | `checking` |
| `Confirmed` | `confirmed` |
| `Stale` | `stale` |
| `Pending` | `pending` |
| `CannotConfirm` | `cannot-confirm` |

### Activity state

| Engine activity state | External value |
| --- | --- |
| `Running` | `running` |
| `Waiting(_)` | `waiting` |
| `Finished(Completed)` | `completed` |
| `Finished(Confirmed)` | `confirmed` |
| `Finished(Failed)` | `failed` |
| `Finished(Skipped)` | `skipped` |
| `Finished(Interrupted)` | `interrupted` |
| `Finished(Unconfirmed)` | `unconfirmed` |
| `Finished(Inconclusive)` | `inconclusive` |

The specific wait reason is intentionally not published in version 0.

### Progress coverage

| Engine coverage | External value |
| --- | --- |
| `Unavailable` | `unavailable` |
| `Indeterminate` | `indeterminate` |
| `Partial` | `partial` |
| `Determined` | `determined` |

### Units

The adapter maps every current `Unit` variant to a distinct key: `bytes`, `bytes-read`,
`bytes-received`, `bytes-written`, `bytes-submitted`, `bytes-submitted-this-attempt`,
`bytes-confirmed`, `bytes-hashed`, `requests`, `pages`, `items`, `ancestors`,
`recovery-records`, `records`, `files`, `observations`, `entries-visited`,
`entries-completed`, `directories`, `snapshot-items`, `checksums-reused`,
`items-compared`, `pages-received`, `pages-requested`, `items-collected`,
`directories-pending`, `changes`, `items-checked`, `queries`, `analyses` and
`plan-operations`.

### Action and step kinds

Action kinds currently include `sync.prepare`, `sync.check-local`, `sync.check-remote`,
`sync.analyze`, `sync.download`, `sync.upload`, `sync.create-folder`, `sync.move`,
`sync.rename`, `sync.trash`, `sync.project-shortcut`, `sync.update-information`,
`sync.verify`, `sync.recover`, `sync.record-conflict` and `sync.read-information`.

Step kinds currently include `step.prepare`, `step.read-information`, `step.read-local`,
`step.read-remote`, `step.read-changes`, `step.check-access`, `step.check-identity`,
`step.check-destination`, `step.check-preconditions`, `step.analyze`,
`step.prepare-transfer`, `step.transfer`, `step.hash`, `step.verify-integrity`,
`step.dispatch`, `step.update-status`, `step.request-observation`, `step.apply`,
`step.publish`, `step.persist`, `step.confirm`, `step.check-prior-effect`, `step.recover`,
`step.resolve-parents`, `step.await-confirmation`, `step.await-resource`, `step.compare`,
`step.deliver` and `step.roll-back`.

These keys are not translated. Presentation text belongs to the consumer.

## Privacy

The default is restrictive. Unless the user enables **Share Synchronization Details** in
DriveSync preferences:

- no `label` key appears in an account;
- no `file_name` key appears in an action;
- `details_shared` is `false`.

When the preference is enabled:

- `label` is the account's local display name, never its email address;
- `file_name` is a single name component taken from the item's display name or local path
  basename, never an absolute path.

Disabling the preference immediately publishes a new snapshot with those keys removed.
Applications that already received a snapshot cannot have that copy revoked. The
preference dialog states this limitation.

The adapter never publishes credentials, tokens, email addresses, provider user IDs,
absolute paths in Desktop1, remote IDs, file contents, Inventory records, authenticated URLs, raw
provider responses, internal errors or SQL. `provider` is the provider kind (for example
`google`), not a user identity. `id` is an opaque random account identifier.

## Files1: managed synchronization roots

The same profile bus name exposes `/com/rtosta/DriveSync/Files`, interface
`com.rtosta.DriveSync.Files1`. `GetSyncRoots() → (t, as)` returns the current
revision and complete sorted, deduplicated list of absolute UTF-8 local root paths.
`SyncRootsChanged(t, as)` carries the replacement list when it changes.
Revisions are independent of Desktop1 and scoped to the bus owner.

Roots come from completed local configuration restored or saved by the application,
filtered against the current Engine account roster. The adapter performs no filesystem
scan or provider query. The emblem indicates management, not synchronization health.
Paths are exposed only when **Share Synchronization Details** is enabled; disabling
it publishes an empty list. Any application with access to the session bus may read
the shared paths; this is not authentication of Nautilus. Desktop1 remains path-free.
Non-UTF-8 paths are omitted rather than converted lossily.

### Root states and actions

`GetRootStates() → (t, a{ss})` returns a revision and complete mapping of published native root paths to state keys. `RootStatesChanged(t, a{ss})` replaces that mapping. Its revision is independent of the root-list and Desktop1 revisions. States are `attention`, `pending`, `checking`, `syncing` and `synced`; consumers must tolerate unknown values. Sharing disabled publishes an empty mapping. If accounts share a path, the most urgent state wins in that order. A root emblem alone denotes management, not a convergence proof. Attention and pending intervention take precedence. Running downloads, uploads, folder creation, moves, renames, trash and shortcut projection produce `syncing`, including during initial checking. Routine verification and waiting do not. Healthy idle roots produce `synced`.

`OpenRoot(s path, s action)` accepts only a currently published root while sharing is enabled. `open` presents the account page; `problems` presents its diagnostics. Unknown roots/actions are rejected with `org.freedesktop.DBus.Error.InvalidArgs`; unavailable application navigation returns `com.rtosta.DriveSync.Unavailable`. It does not grant synchronization or deletion consent.

Roots and item paths are validated native paths suitable for host file managers. Document Portal/FUSE sandbox paths are not published as native paths. The Engine continues using its authorized sandbox root; inability to resolve a native path omits it rather than granting broader filesystem access.

### Per-file queries

`Files1.GetFileStates(as paths) -> a(sssd)` is an additive query for up to 256 absolute
paths supplied by the caller. Each returned tuple contains path, Engine item state,
content availability and transfer fraction (`-1` when unknown). The adapter queries
public Engine views and returns no file details when sharing is disabled; extensions
do not access Inventory or providers. Installed or
running extensions do not prove that a progress surface is visible. No current consumer
acknowledges that capability, so activation retains native transfer notifications.

See [file activation](FILE_ACTIVATION.md) for desktop opening, placeholder notifications and native-reference acceptance.

## Publication and lifecycle

The service follows the application process, not the window. Semantic changes advance the publication revision. Consumers may briefly observe an earlier sample during startup; publication is not an atomic cross-process snapshot guarantee.

Privacy changes apply immediately, including when the bus name is unavailable. Removed accounts cannot reappear through delayed metadata. The service never replaces another owner. Name loss removes access to the object and stops publication; availability resumes after restart. Shutdown releases resources without blocking the caller.

## Flatpak

The application owns only its profile-specific subname. Both manifests therefore add:

```yaml
- --own-name=com.rtosta.DriveSync.Desktop
```

or, for Devel:

```yaml
- --own-name=com.rtosta.DriveSync.Devel.Desktop
```

This is the minimum permission needed to publish the interface. The full session bus is
not exposed and no filesystem permission is added. A sandboxed consumer needs its own
`--talk-name` permission for the corresponding bus name.

## Optional GNOME extensions

DriveSync starts, synchronizes and shuts down independently of installed extensions.
Neither consumer is a service dependency or a progress capability acknowledgement.
The production GNOME Shell extension consumes Desktop1 API 0; Nautilus consumes
Files1 using the native Nautilus 4 ABI. Devel has an isolated bus and is not consumed.
KDE/Dolphin is outside the first Alpha.

Fedora 44, 45 and Rawhide packages are prepared in the respective extension repositories:
[GNOME Shell](https://github.com/drivesync-org/gnome-shell) and
[Nautilus](https://github.com/drivesync-org/nautilus). After the first tagged COPR
build, install using:

```sh
sudo dnf copr enable rafatosta/drivesync
sudo dnf install gnome-shell-extension-drivesync drivesync-nautilus
```

Either package can be installed independently. Start a new login session and enable
`drivesync@drivesync-org.github.io` with GNOME Extensions; restart Nautilus after
installing/updating its extension. Update through `sudo dnf upgrade`. Refer to the
consumer repositories for Shell version constraints and standalone release packages.

Preferences → Desktop Integration links to both extensions. Sharing details is
optional for GNOME Shell basic health and required for Nautilus roots/file states.
Turning sharing off publishes no labels, file names, roots or file states, but still
publishes basic Desktop1 health. It does not disable synchronization or uninstall
extensions. Closing the window leaves status available if background execution
continues; quitting removes both D-Bus interfaces. Consumers clear live state and
reconnect to the new owner after restart. Nautilus may retain inactive cached root
markers, never cached synchronization health.

## Example snapshot

This abbreviated GVariant dictionary illustrates field types; omitted fields and populated account/action dictionaries are defined in the tables above:

```text
{'revision': <uint64 3>, 'updated_at_ms': <uint64 1700000000000>,
 'state': <'unconfigured'>, 'health': <'checking'>, 'progress': <'unavailable'>,
 'active_accounts': <uint32 0>, 'working_accounts': <uint32 0>,
 'waiting_accounts': <uint32 0>, 'attention_accounts': <uint32 0>,
 'conflict_count': <uint32 0>, 'details_shared': <false>, 'accounts': <@aa{sv} []>}
```

The field tables above define populated account, action and progress dictionaries. Contract tests in [desktop integration tests](../src/services/desktop_integration/tests/contract.rs) validate executable snapshots.

## Inspecting the interface

With DriveSync running:

```sh
busctl --user introspect \
  com.rtosta.DriveSync.Desktop \
  /com/rtosta/DriveSync/Desktop

gdbus call --session \
  --dest com.rtosta.DriveSync.Desktop \
  --object-path /com/rtosta/DriveSync/Desktop \
  --method org.freedesktop.DBus.Properties.Get \
  com.rtosta.DriveSync.Desktop1 ApiVersion

gdbus monitor --session --dest com.rtosta.DriveSync.Desktop
```

Replace the bus name with `com.rtosta.DriveSync.Devel.Desktop` for the Devel profile.

## Limitations

- The API exists only while DriveSync is running. There is no separate D-Bus service activation; application login autostart is independent.
- Version 0 publishes the selected current step, not every concurrent step or pending item.
- Wait reasons, recent outcomes, source waits, audit horizons and unattached steps are not
  published.
- Action and step identities are process-local and change after restart.
- Action and step kind keys are raw Engine keys and may grow.
- `provider` is always visible. It identifies the provider kind, not the account.
- The snapshot is not paginated. A very large number of concurrent actions is bounded only
  by the Engine and D-Bus message limits.
- Name loss or a missing session bus at startup is not retried until the next process start.
- Isolated bus tests do not establish installed Flatpak or live desktop acceptance.
