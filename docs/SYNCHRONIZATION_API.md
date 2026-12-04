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
