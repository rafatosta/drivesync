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
