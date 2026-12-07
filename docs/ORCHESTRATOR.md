# Synchronization Orchestrator

## Purpose
Coordinate account-scoped synchronization from consolidated evidence through analysis, execution and confirmation.

## Responsibilities
Own admission, worker lifecycle, pending work, ordered dispatch, audit scheduling and publication of synchronization state. Coordinate recovery and reject obsolete evidence or results.

## Boundaries
Analyzer decides; Operations executes; Inventory persists; Detectors collect and consolidate evidence. The Orchestrator coordinates these responsibilities without duplicating their policies.

## Principles
Preserve account, root and session isolation. Idle workers do not prove convergence. Confirmation requires current, sufficient evidence and verified effects. Uncertainty and pending work must remain distinguishable from confirmed synchronization. Observability must not change functional decisions.

Implementation contracts and scheduling details belong in Rustdoc and tests.

## Account policy and deletion consent

The coordinator restricts executable plans to the configured synchronization direction and deletion policy before admitting effects. The executor enforces direction and deletion restrictions during execution and recovery as well. A one-way policy may deliberately preserve destination-only changes; audits identify policy-ignored records separately from equivalent replicas.

Deletion review is account- and session-scoped. Consent covers only the displayed current item evidence and proposed target. Changed evidence, scope replacement and restart invalidate pending review IDs. A declined request preserves the destination. Unrelated work continues while review is pending. An admitted durable intent retains its ordinary conditional recovery semantics; consent never bypasses execution preconditions or recoverable trash requirements.
