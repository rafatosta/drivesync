# Google

Google Drive REST API v3, conditional Drive v2 endpoints where required, OAuth 2.0 and OpenID Connect are implemented through provider-specific interfaces.

The client maps protocol operations, typed responses and errors. It does not own credentials, application jobs or synchronization decisions. Network I/O must not block GTK; streaming transfers preserve backpressure and confirmed protocol offsets. Uncertain effects must not be treated as safe retries.

## Safety

Permanent file and directory deletion is prohibited. Permanent deletion APIs retain their signatures, emit a warning and return a local unsupported-operation error without network effects. Use recoverable trash only; never silently redirect a permanent deletion call. Comment and permission removal is distinct from file deletion.

Conditional writes require an explicit strong ETag from the appropriate endpoint. Missing or weak validators cannot be invented from revisions; precondition failures must not trigger unconditional fallback. Verify effects after writes.

OAuth identity tokens require cryptographic verification; test endpoint overrides must remain restricted to loopback. Credentials must not be persisted by the provider.

Consult Rustdoc and executable tests for technical contracts.
