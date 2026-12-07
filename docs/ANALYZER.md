# Analyzer

## Purpose

Evaluate consolidated synchronization evidence and determine appropriate synchronization decisions.

## Responsibilities

- Validate scope, identities and supplied evidence.
- Compare local and remote observations against the confirmed baseline.
- Identify changes, conflicts, unsupported representations and insufficient evidence.
- Determine applicable operations and assess their feasibility.
- Resolve fully observed remote file-name collisions using confirmed Inventory associations and stable remote IDs.

## Boundaries

Analysis is synchronous and uses only supplied facts. It does not perform I/O, execute operations, modify persistent state or coordinate workers. Orchestrator owns admission and coordination, Operations owns execution, and Inventory owns durable state.

## Principles

Preserve account and root isolation. Indeterminate evidence establishes neither confirmed absence nor incompatibility. Decisions must not authorize destructive effects based on insufficient evidence. Name-collision plans keep the existing name for the confirmed association, or the lowest stable remote identity when no association exists; remaining files receive the first available numeric suffix. The provider revalidates each destination and the Engine observes the result before planning later work. Recoverable trash, content conflict choices and provider-native representations must respect their applicable evidence and authorization requirements.

Observability describes analysis activity and decisions without changing functional behavior. A completed decision does not establish execution or convergence.

## Technical reference

Decision contracts, evidence requirements, instrumentation and implementation details belong in Rustdoc, source code and automated tests.
