//! Account-scoped review of current deletion proposals; no UI or credentials cross this API.
use super::*;
use crate::{AccountId, DeletionRequest, EngineResult, SynchronizationErrorKind};
impl Engine {
    /// Lists only unanswered, current proposals in the active account scope.
    pub async fn pending_deletions(
        &self,
        account_id: AccountId,
    ) -> EngineResult<Vec<DeletionRequest>> {
        let inner = self.inner.clone();
        self.runtime()
            .spawn(async move {
                let sessions = inner.synchronizations.lock().await;
                let session = sessions.get(&account_id).ok_or_else(|| {
                    super::synchronization::error(SynchronizationErrorKind::Stopped)
                })?;
                Ok(session.orchestrator.consent.pending())
            })
            .await
            .map_err(|_| super::synchronization::error(SynchronizationErrorKind::Stopped))?
    }
    /// Rejects the whole answer if any ID has expired; approval never covers later proposals.
    pub async fn answer_deletions(
        &self,
        account_id: AccountId,
        ids: Vec<String>,
        allow: bool,
    ) -> EngineResult<bool> {
        let inner = self.inner.clone();
        self.runtime()
            .spawn(async move {
                let sessions = inner.synchronizations.lock().await;
                let session = sessions.get(&account_id).ok_or_else(|| {
                    super::synchronization::error(SynchronizationErrorKind::Stopped)
                })?;
                Ok(session.orchestrator.answer_deletions(&ids, allow))
            })
            .await
            .map_err(|_| super::synchronization::error(SynchronizationErrorKind::Stopped))?
    }
}
