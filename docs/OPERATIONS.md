# Synchronization Operations

## Purpose
Execute admitted synchronization decisions safely and report their verified or uncertain effects.

## Responsibilities
Own operation execution, transfer integrity, recoverable trash, conflict publication, execution journaling and recovery of interrupted or uncertain effects. Select the appropriate provider executor.

## Boundaries
Analyzer determines decisions, Orchestrator coordinates admission and dispatch, Inventory persists durable evidence. Operations must not silently reinterpret synchronization policy.

## Safety principles
Preserve account and root isolation, validate preconditions, and protect existing data during publication. Never permanently delete files or directories; refuse when recoverable trash is unavailable. Verify integrity independently of weak provider comparison evidence. Preserve recovery evidence across interruptions; uncertain effects must not be reported as confirmed. Unsupported providers must not fall back to another provider.

Implementation contracts, journal protocols and instrumentation belong in Rustdoc and tests.

## Local deletion boundary

A local deletion is the confirmed absence of a previously synchronized incarnation from the synchronized local tree. Its destination outside that tree, desktop-trash state and external removal mechanism do not determine reconciliation. Complete readable scope evidence must exclude internal moves and renames; unavailable roots, unreadable paths and incomplete captures suspend deletion admission.

Operations revalidate scoped absence and the pinned root before provider trash and during recovery. Missing local ancestors may retain their verified historical parent association only for deletion and its confirmed tombstone. Remote changes, authorization, selected direction, explicit deletion consent and provider conditional-write checks remain mandatory. DriveSync itself only performs recoverable trash operations.

Refusing a deletion requests recovery of both replicas. Restore missing local ancestors before children, preserve each item’s confirmed local representation, and conditionally untrash the original provider identity. A refused descendant protects its ancestors. Recovery must never overwrite a newly occupied path, silently recreate a different remote identity, or suppress genuine concurrent changes. Explicit recovery is independent of the direction selected for automatic synchronization.
