# Desktop integration

DriveSync publishes a read-only, versioned view of its synchronization state on the
user session bus. The API lets desktop components such as a GNOME Shell extension show
whether accounts are synchronized, what is currently happening and whether attention is
needed without linking to DriveSync's Rust crates or reading its files.

The adapter is an application-layer consumer of the [public synchronization views](SYNCHRONIZATION_API.md).
It subscribes once to `Engine::subscribe_synchronization_view()`, projects the latest
immutable sample and publishes semantic changes. It does not start workers, request audits,
query providers or read Inventory.

## Internal module ownership

`services/desktop_integration/mod.rs` owns the application slot, shared state and privacy
entry point. Private `lifecycle.rs` starts the service, reconciles registration and cancels
its tasks on drop. `subscription.rs` receives the single global Engine cursor and projects
semantic updates; `metadata.rs` retains the existing bounded/coalesced account queries,
sequence guards and explicit roster refresh. Moving these implementations does not add
queries, subscriptions, retries or publications.

`contract.rs`, `interface.xml`, `dbus.rs`, `projection.rs` and `publisher.rs` retain the
existing wire contract, registration, mapping and semantic revision rules unchanged.
Tests are grouped under `tests/` by contract, projection, publisher and integration;
`tests/mod.rs` owns shared fixtures once. Existing isolated-bus tests should run in
separate processes: sequential libtest cases still use different threads, and GLib
thread-bound deferred cleanup can abort a combined run, including on the original checkout.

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

The interface exposes two standard read-only properties. It defines no methods and no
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
absolute paths, remote IDs, file contents, Inventory records, authenticated URLs, raw
provider responses, internal errors or SQL. `provider` is the provider kind (for example
`google`), not a user identity. `id` is an opaque random account identifier.

## Publication and lifecycle

One process-wide adapter is created after `Engine::open` and `list_accounts` during startup.
It lives in the application `Context`, so closing a window does not stop it. The service
follows the process lifetime and is released during application shutdown.

The adapter:

1. subscribes to the global Engine view before its first asynchronous step;
2. establishes a private session-bus connection;
3. reconciles the newest Engine view into the snapshot before exporting the object;
4. exports the object and requests the profile name with `DO_NOT_QUEUE`, never
   replacing another owner;
5. reconciles again after name acquisition and publishes the updated initial snapshot;
6. continues consuming the same global subscription, comparing semantic content and
   incrementing the publication revision only when that content changes.

The pre-export reconciliation includes changes received while connecting. Name acquisition
is asynchronous: a consumer can briefly observe the pre-acquisition sample if the Engine
changes during `RequestName`, before the post-acquisition continuation runs. This is not
an atomic cross-process snapshot guarantee. Both reconciliations use the current privacy
choice and reject older Engine revisions; no Engine lock is taken.

Roster changes allow a local account-list refresh. Account renames that do not alter the
Engine view are followed by an explicit metadata refresh from the current UI flows.
Functional state is published immediately, without waiting for optional labels/providers.
The automatic policy is event-driven and bounded:

- Only one automatic task runs at a time; it performs at most two queries.
- An error or a response adding no metadata for a currently present account stops the task.
- Even a partial response does not retry merely because metadata is still missing.
- One complementary query is allowed only if the first response adds metadata and the
  roster changed while it was pending. Further changes during the complement are consumed
  without extending the task.
- The examined roster is remembered, including the current roster when a task stops.
  Publications changing only progress, state, counters or revisions cannot retry it.
  A subsequent account-set change permits a new attempt when metadata is missing.
- Explicit refresh requests remain available independently of the automatic gate.

There is no polling, timer or automatic backoff. Sequence tokens discard replies older
than an applied result or authoritative update. Every accepted response is filtered through
the current Engine roster and projected with current privacy, so removed accounts cannot
be restored by delayed metadata. Shutdown aborts the automatic task and rejects late replies.

### Resource lifecycle and name ownership

Registering the object and requesting the name are two steps of one initialization. Until
the bus gives a definitive `RequestName` reply, a guard owns the exported object and any
name the bus might have granted. If initialization fails, times out, is cancelled, the
bus refuses the name, or the task is dropped before the reply is processed, the guard
unregisters the object and — only when ownership was still uncertain — asynchronously
releases the name. A definitive refusal (the name is already owned) never triggers a
release request, since this connection never held it. Ownership and the exported object
are transferred to the running `DbusService` only once acquisition is confirmed.

### Privacy, name loss and shutdown

Updating the in-memory snapshot, applying the privacy preference, and the object's
availability on the bus are independent concerns. Disabling **Share Synchronization
Details** immediately removes labels and file names from the in-memory snapshot and, when
the service currently owns its name, publishes the change; it never depends on bus
ownership to take effect. Losing the well-known name is treated as a loss of availability:
the object is unregistered and its signal subscription is cancelled immediately, so no
client reached through the previous well-known name — or through this connection's own
unique name — can still read the old snapshot. A production connection is private to this
adapter, so losing the name also closes the connection; a connection supplied by a test
harness only has its object and name released, which never disturbs another owner.

Shutdown — whether from a losing the name, application quit, or an explicit stop — never
performs a blocking D-Bus call on the calling thread. The object and its signal
subscription are released synchronously and locally; releasing the acquired name (or
closing a private connection) is requested without waiting for a reply, using GIO's
non-blocking APIs. Cleanup is idempotent: repeating it after the resources are already
gone is a no-op. A subscription to the Engine's global view is cancelled by dropping its
cursor; no background task survives the adapter.

A second DriveSync process cannot take the name. If the name is already owned, the adapter
logs and leaves the existing owner in place. If the session bus is unavailable at startup,
the adapter logs and returns without affecting synchronization or the GUI. If the name is
lost later, it stops emitting and does not attempt aggressive recovery. The interface
becomes available again only after a restart.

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

## Validation

Deterministic tests cover the XML contract, GVariant model, privacy stripping, semantic
revisioning, classification mappings, unit mappings and item-name sanitization. An ignored
integration test creates an isolated `GTestDBus` bus, registers the object, calls
`Properties.Get` and `Properties.GetAll`, reads `Introspect`, emits a changed snapshot and
observes `PropertiesChanged`:

```sh
cargo test --offline --bin drivesync \
  serves_properties_and_publishes_changes_on_an_isolated_bus -- --ignored
```

The isolated test does not prove installed Flatpak permissions, a live GNOME extension or
real-provider synchronization.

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
- Account rename refreshes depend on the current UI mutation paths. A future mutation path
  must call the same metadata refresh.
- Name loss or a missing session bus at startup is not retried until the next process start.
- No installed Flatpak, live GNOME Shell extension or real-account acceptance has been
  performed for this interface.
