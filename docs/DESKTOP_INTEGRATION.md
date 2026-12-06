# Desktop integration

DriveSync publishes a read-only, versioned view of its synchronization state on the
user session bus. The API lets desktop components such as a GNOME Shell extension show
whether accounts are synchronized, what is currently happening and whether attention is
needed without linking to DriveSync's Rust crates or reading its files.

The adapter is an application-layer consumer of the [public synchronization views](SYNCHRONIZATION_API.md).
It subscribes once to `Engine::subscribe_synchronization_view()`, projects the latest
immutable sample and publishes semantic changes. It does not start workers, request audits,
query providers or read Inventory.

## Bus contract

| Item | Value |
| --- | --- |
| Production bus name | `com.rtosta.DriveSync.Desktop` |
| Devel bus name | `com.rtosta.DriveSync.Devel.Desktop` |
| Object path | `/com/rtosta/DriveSync/Desktop` |
| Interface | `com.rtosta.DriveSync.Desktop1` |
| API version | `1` |
| Transport | User session bus only |

The bus name is the native application identity plus `.Desktop`. The object path and
interface are shared by both profiles. There is no service activation, autostart entry or
second process. Consumers see the interface only while DriveSync is running.

The Desktop1 interface exposes two standard read-only properties. It defines no methods and no
private signals. `org.freedesktop.DBus.Properties` and
`org.freedesktop.DBus.Introspectable` are provided by GDBus.

### Interface XML

The executable embeds this canonical definition:

```xml
<node>
  <interface name="com.rtosta.DriveSync.Desktop1">
    <property name="ApiVersion" type="u" access="read">
      <annotation
        name="org.freedesktop.DBus.Property.EmitsChangedSignal"
        value="const"/>
    </property>

    <property name="Snapshot" type="a{sv}" access="read">
      <annotation
        name="org.freedesktop.DBus.Property.EmitsChangedSignal"
        value="true"/>
    </property>
  </interface>
</node>
```

`ApiVersion` is the unsigned integer `1`. A consumer must check it before interpreting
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

The specific wait reason is intentionally not published in version 1.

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

## Example snapshot

The following is representative GVariant text for a private snapshot. Dictionary order is
not significant.

```text
{
  'revision': <uint64 3>,
  'updated_at_ms': <uint64 1700000000000>,
  'state': <'syncing'>,
  'health': <'pending'>,
  'progress': <'partial'>,
  'active_accounts': <uint32 1>,
  'working_accounts': <uint32 1>,
  'waiting_accounts': <uint32 0>,
  'attention_accounts': <uint32 1>,
  'conflict_count': <uint32 1>,
  'details_shared': <false>,
  'featured': <{
    'id': <'1.2.3.4.5'>,
    'kind': <'sync.download'>,
    'direction': <'to-local'>,
    'state': <'running'>,
    'current_step': <{
      'id': <'1.2.3.4.5:2'>,
      'kind': <'step.transfer'>,
      'state': <'running'>,
      'progress': <{
        'kind': <'determined'>,
        'unit': <'bytes-received'>,
        'completed': <uint64 10>,
        'total': <uint64 100>,
        'bytes_per_second': <uint64 2048>
      }>
    }>,
    'progress': <{'kind': <'indeterminate'>}>
  }>,
  'accounts': <[
    {
      'id': <'opaque-account'>,
      'provider': <'google'>,
      'configured': <true>,
      'state': <'syncing'>,
      'health': <'pending'>,
      'convergence': <'pending'>,
      'featured': <{
        'id': <'1.2.3.4.5'>,
        'kind': <'sync.download'>,
        'direction': <'to-local'>,
        'state': <'running'>,
        'current_step': <{
          'id': <'1.2.3.4.5:2'>,
          'kind': <'step.transfer'>,
          'state': <'running'>,
          'progress': <{
            'kind': <'determined'>,
            'unit': <'bytes-received'>,
            'completed': <uint64 10>,
            'total': <uint64 100>,
            'bytes_per_second': <uint64 2048>
          }>
        }>,
        'progress': <{'kind': <'indeterminate'>}>
      }>,
      'actions': <[
        {
          'id': <'1.2.3.4.5'>,
          'kind': <'sync.download'>,
          'direction': <'to-local'>,
          'state': <'running'>,
          'current_step': <{
            'id': <'1.2.3.4.5:2'>,
            'kind': <'step.transfer'>,
            'state': <'running'>,
            'progress': <{
              'kind': <'determined'>,
              'unit': <'bytes-received'>,
              'completed': <uint64 10>,
              'total': <uint64 100>,
              'bytes_per_second': <uint64 2048>
            }>
          }>,
          'progress': <{'kind': <'indeterminate'>}>
        }
      ]>,
      'attention': <{
        'conflicts': <uint32 1>,
        'failures': <uint32 0>,
        'pending': <uint32 2>,
        'intervention': <false>,
        'unconfirmed_effects': <true>
      }>
    }
  ]>
}
```

With details shared, the same account additionally contains `'label': <'Work'>`, and each
action contains `'file_name': <'report.pdf'>`. `details_shared` becomes `true`.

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

- The API exists only while DriveSync is running. There is no autostart or activation.
- Version 1 publishes the selected current step, not every concurrent step or pending item.
- Wait reasons, recent outcomes, source waits, audit horizons and unattached steps are not
  published.
- Action and step identities are process-local and change after restart.
- Action and step kind keys are raw Engine keys and may grow.
- `provider` is always visible. It identifies the provider kind, not the account.
- The snapshot is not paginated. A very large number of concurrent actions is bounded only
  by the Engine and D-Bus message limits.
- Name loss or a missing session bus at startup is not retried until the next process start.
- Isolated bus tests do not establish installed Flatpak or live desktop acceptance.

## File activation and availability

The shared MIME package registers `application/x-drivesync-placeholder` with a magic
header and `.dsync` suffix. Desktop invocation forwards file arguments to the primary
application, including while its window is hidden. Activation calls the public Engine
materialization API and uses `GtkFileLauncher` for the resulting conventional file;
Flatpak opening therefore uses the desktop portal. Errors preserve recoverable content
and produce a native notification. No dedicated progress window is created.

`Files1.GetFileStates(as paths) -> a(sssd)` is an additive query for up to 256 absolute
paths supplied by the caller. Each returned tuple contains path, Engine item state,
content availability and transfer fraction (`-1` when unknown). The adapter queries
public Engine views and returns no file details when sharing is disabled; extensions
do not access Inventory or providers. Installed or
running extensions do not prove that a progress surface is visible. No current consumer
acknowledges that capability, so activation retains native transfer notifications.


## Native Google document references

Docs, Sheets, Slides, Forms and Drawings use `.dsgdoc`, `.dsgsheet`, `.dsgslides`,
`.dsgform` and `.dsgdraw`, respectively, in both retrieval modes. These are DriveSync
formats, with distinct `application/x-drivesync-google-*` MIME types and icons. They
are not compatible with Google's `.gdoc`/`.gsheet`/`.gslides` pointer files, which
[Google already uses](https://knowledge.workspace.google.com/admin/drive/set-up-drive-for-desktop-for-your-organization).
Unknown native MIME types remain unsupported rather than being guessed or exported.
A remote name is preserved literally under the current path policy and receives one
managed suffix. Removing a logical `.txt` extension changes the remote name; the
managed suffix is never sent to Google. A binary ending in a similar suffix remains
binary unless its content and trusted association establish a reference.

The existing bounded, versioned reference envelope is reused with a separate
`DriveSync native reference` magic header and `OpenRemote` action. It carries account,
provider, root, logical item and remote item identities plus the provider MIME category.
It contains no URL, credential or document content. The schema rejects extra fields,
unknown versions, invalid identities and unsupported categories. An artifact digest
establishes reference integrity only. `.dsync` retains its own header and binary
materialization semantics.

| Owner | Responsibility |
| --- | --- |
| Google provider | Native categories, extensions, local MIME/icon keys, canonical artifact and fixed official HTTPS browser destination. |
| Reference envelope and scanner | Bounded parsing and normalized local representation evidence, without assigning identity from bytes. |
| Context and Inventory | Scope, inode association, current paths, baseline and observation revisions. |
| Analyzer | Metadata reconciliation, existing conflict choices and proven legacy-migration admission. |
| Operations | Revalidation, anchored filesystem access, tagged staging, publication, trash receipts and durable confirmation. |
| Orchestrator and Engine | Existing identity/path reservations and per-session scheduling; public read-only activation request. |
| Application | Forward multiple file arguments to the primary instance, hold it during async activation, launch the default browser through GTK/GIO and report errors. |

Activation selects the account from an active authorized root, then checks the
Inventory association and freshly read descriptor/inode through the executor's
anchored filesystem mechanisms. Payload account fields cannot select another account.
The provider constructs the official HTTPS URL from a validated opaque ID, accepting
no user-supplied scheme, host, userinfo or command. The browser uses its own Google
session; delegation does not promise access. Previously confirmed references can be
delegated while offline, without claiming offline document availability. Account
removal, copies, edits, ambiguous associations and removed representation suffixes
refuse activation. Native references never request binary download or export.

Native metadata uses the existing B/L/R plans, conflict consent, revision revalidation,
identity/path reservations, dependencies and concurrency limit. Healthy references
remain synchronized with remote-only availability. Local and remote deletions retain
the ordinary session trash authorization and safety barriers. Copying or editing
reference bytes cannot create a document or upload the artifact.

Migration requires a confirmed Workspace projection, matching scoped remote identity,
the original local incarnation and exact canonical legacy HTML bytes. A suffix or
redirect alone is insufficient. The normal plan publishes a tagged, synced stage to
an unoccupied new destination before retiring the HTML through recoverable trash.
The stage inode and trash receipt are durable checkpoints; SQLite and filesystem
changes are not treated as atomic. Recovery revalidates remote metadata, checks the
original execution marker and resumes only attributable publication/retirement.
Collisions and insufficient evidence preserve files and remain pending. Migration
does not mutate remote metadata and repeated runs preserve the remote ID.

### Desktop acceptance procedure

Build/install the Devel manifest without changing default-application preferences.
Confirm each MIME and icon in Nautilus and with `gio info`. Test a double click and
multiple-file invocation with the application running, hidden and stopped; verify
browser launch via the portal, no main-window presentation and no transfer activity.
Repeat with an invalid descriptor, removed account, cross-root copy and offline
network. Confirm that the browser's own unauthorized session reports access failure.
Repeat after a package update and inspect both production and Devel MIME exports.
Automated SDK, isolated MIME-database and Harness tests do not establish these manual
installed-desktop checks; report them separately when they have actually run.
