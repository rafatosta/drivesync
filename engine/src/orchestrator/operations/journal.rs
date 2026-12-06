//! Optimistic execution checkpoints committed before any staged publication or upload continuation.
//!
//! Adapted from Kung and Robinson (1981), <https://doi.org/10.1145/319566.319567>:
//! read/plan, revalidate relevant observations, then use Inventory's transactional
//! revision check. A rejected local commit does not roll back a filesystem/network
//! effect. Durable reserved identities and checkpoints instead drive recovery.
//! SQLite provides local atomicity; this is not a distributed transaction or ARIES.
//!
//! For the distinction between logging, durable intent, checkpoints and restart
//! recovery, see Gray and Reuter, *Transaction Processing: Concepts and Techniques*
//! (Morgan Kaufmann, 1993), chapters 9–11,
//! <https://www.vldb.org/dblp/db/books/dbtext/Gray93.html>.
//! The Engine records evidence for subsequent reconciliation of external effects;
//! it does not implement database-level undo/redo across the filesystem and provider.
//! See Operations recovery tests and the Harness recovery scenarios for uncertain
//! effects and restart validation.
use super::*;
use std::sync::Mutex;

/// Durable execution evidence; checkpoint failure must prevent dependent effects.
pub(super) trait ExecutionJournal: Send + Sync {
    fn record(&self) -> RecoveryRecord;
    fn check_current(&self) -> Result<(), OperatorError> {
        Ok(())
    }
    fn observation_guard(&self) -> Option<&crate::orchestrator::observations::Guard> {
        None
    }
    fn checkpoint(&self, checkpoint: RecoveryCheckpoint) -> Result<(), OperatorError>;
}
pub(super) struct Journal {
    inventory: Arc<Inventory>,
    request: ExecuteOperationRequest,
    state: Mutex<(u64, RecoveryRecord)>,
    guard: Option<crate::orchestrator::observations::Guard>,
}
impl Journal {
    pub(super) fn new(
        inventory: Arc<Inventory>,
        request: ExecuteOperationRequest,
        revision: u64,
        record: RecoveryRecord,
    ) -> Self {
        Self {
            inventory,
            request,
            state: Mutex::new((revision, record)),
            guard: None,
        }
    }
    pub(super) fn controlled(
        mut self,
        guard: Option<crate::orchestrator::observations::Guard>,
    ) -> Self {
        self.guard = guard;
        self
    }
    pub(super) fn revision(&self) -> Option<u64> {
        self.state.lock().ok().map(|state| state.0)
    }
}
impl ExecutionJournal for Journal {
    fn check_current(&self) -> Result<(), OperatorError> {
        if self.guard.as_ref().is_none_or(|g| g.current()) {
            Ok(())
        } else {
            Err(OperatorError::new(
                OperatorErrorKind::ObservationInvalidated,
            ))
        }
    }
    fn observation_guard(&self) -> Option<&crate::orchestrator::observations::Guard> {
        self.guard.as_ref()
    }
    fn record(&self) -> RecoveryRecord {
        self.state.lock().unwrap().1.clone()
    }
    fn checkpoint(&self, checkpoint: RecoveryCheckpoint) -> Result<(), OperatorError> {
        let phase = if matches!(
            &checkpoint,
            RecoveryCheckpoint::Transfer(_) | RecoveryCheckpoint::RestartTransfer(_)
        ) {
            Phase::CheckpointTransfer
        } else {
            Phase::Checkpoint
        };
        let mut span = Span::start(phase, State::Waiting(Wait::Inventory));
        let inventory_context = span.activity_context();
        let result = (|| {
            let mut state = self.state.lock().map_err(|_| filesystem::stale())?;
            let receipt = self.inventory.write_with_context(
                InventoryWrite {
                    operation_id: self.request.execution_id.clone(),
                    item_id: self.request.operation.item_ref.clone(),
                    identity: self.request.identity.clone(),
                    expected_revision: Some(state.0),
                    effect: PersistedEffect::RecoveryCheckpoint(checkpoint.clone()),
                    recorded_at: now(),
                },
                inventory_context.as_ref(),
            );
            span.receipt(receipt.status);
            if receipt.status != WriteStatus::Written {
                return Err(filesystem::stale().uncertain());
            }
            state.0 = receipt.revision.ok_or_else(filesystem::stale)?;
            match checkpoint {
                RecoveryCheckpoint::LocalTrash(reference) => state.1.local_trash = Some(reference),
                RecoveryCheckpoint::ConflictArchive(id) => state.1.conflict_archive = Some(id),
                RecoveryCheckpoint::LocalStage(identity) => state.1.stage_identity = Some(identity),
                RecoveryCheckpoint::Transfer(transfer)
                | RecoveryCheckpoint::RestartTransfer(transfer) => {
                    state.1.transfer = Some(transfer)
                }
                RecoveryCheckpoint::RemoteAncestry(ancestors) => {
                    state.1.remote_ancestry = Some(ancestors)
                }
            }
            Ok(())
        })();
        span.result(&result);
        result
    }
}
