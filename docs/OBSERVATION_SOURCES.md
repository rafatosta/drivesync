# Functional observation sources

## Purpose
Collect local and remote evidence and consolidate it for synchronization decisions.

## Responsibilities
- Scanner collects root-bound local content and metadata evidence.
- Detectors observe local and remote changes and report coverage and uncertainty.
- Context correlates observations, identities and persisted baseline evidence into consolidated items.
- Provider adapters interpret remote identity, metadata, revisions, capabilities and representations.

## Boundaries
Observation and consolidation do not decide or execute synchronization operations. Analyzer evaluates the resulting evidence; Orchestrator coordinates lifecycle and admission.

## Principles
Preserve account and root scope, distinguish missing evidence from confirmed absence, and reject stale or incomplete evidence when it cannot support a decision. Equal names or lengths alone do not establish identity or content equality. Provider-specific evidence must retain its semantics. Observation must not authorize destructive effects.

Implementation contracts, collection strategies and instrumentation belong in Rustdoc and tests.
