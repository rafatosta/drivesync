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
