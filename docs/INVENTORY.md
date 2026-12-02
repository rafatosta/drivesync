# Inventory

## Purpose
Maintain durable, account-isolated synchronization evidence and operation state.

## Responsibilities
Persist observations, confirmed baselines, revisions, conflicts, operation journals and recovery evidence. Provide transactional access and execution ownership mechanisms.

## Boundaries
Inventory stores facts; it does not collect observations, decide synchronization or execute filesystem or provider effects.

## Principles
Preserve account and root isolation. Advance confirmed baselines only with sufficient verified evidence. Preserve atomicity and recovery information; distinguish unavailable persistence from successful writes. Concurrent access must not invalidate execution ownership or silently overwrite newer evidence.

Storage contracts, transaction semantics and instrumentation belong in Rustdoc and tests.
