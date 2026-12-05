# Public synchronization views

The Engine exposes immutable global and account-scoped synchronization views through its public Rust API. Consumers subscribe to changes independently of worker or page selection. See the Rustdoc of `drivesync_engine::sync_view` and `Engine` for types, signatures and examples.

## Consumer guarantees

- Global views represent the account roster; account views represent a known account across worker restarts. Unknown or removed accounts have no account view.
- Subscribers receive the latest available revision; intermediate samples may be coalesced. Dropping a subscriber does not stop synchronization.
- Action and stage identities are process-local. Progress can be unknown and sampled stages may be missed.
- Functional synchronization health, current activity, attention and availability are distinct. Idle or a completed transfer does not establish convergence.
- Confirmed effects require verified evidence and committed persistence. Conflict choices remain revision-bound.
- Consumers render public evidence and route user actions through public Engine contracts; they do not infer destructive decisions.

External desktop consumers use the versioned [D-Bus contract](DESKTOP_INTEGRATION.md).

## Per-item health

The Engine also offers a passive catalog of known items in a started account scope. It uses
existing Context observations, Inventory evidence and current coordination, without scanning,
requesting provider data or starting an audit. The catalog is a sample, not an event log.

Items distinguish unverified evidence, waiting work, synchronization in progress, confirmed
synchronization, conflicts and conditions requiring attention. The reason is separate from the
compact state. A stopped session cannot issue a fresh synchronized claim. Missing sessions have
no catalog; consumers must not interpret an absent entry as synchronized.

Identity is scoped by account and root and remains independent of the current path. Folder
metadata state is separate from the aggregate health of its known descendants. Per-item evidence
can confirm an unaffected file while another file blocks account convergence. A successful
transfer or an empty recent activity list alone never confirms an item.

This Rust API is additive. The D-Bus protocol and desktop extensions are unchanged.
