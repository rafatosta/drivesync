//! Private asynchronous executor and provider factory boundaries.
use super::{filesystem::Filesystem, journal::ExecutionJournal, models::*};
use crate::models::RemoteId;
use std::{future::Future, pin::Pin};
/// Result of executing one authorized operation through its persistence boundary.
pub(crate) type OperationFuture<'a> = Pin<Box<dyn Future<Output = OperationResult> + Send + 'a>>;
pub(super) type EffectFuture<'a> =
    Pin<Box<dyn Future<Output = Result<AppliedEffect, OperatorError>> + Send + 'a>>;
/// Reconciliation results for durable intents; uncertain effects remain unresolved.
pub(crate) type RecoveryFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Vec<RecoveryResult>, OperatorError>> + Send + 'a>>;
/// Projects the item into the existing public recovery status. Operations publishes technical
/// recovery activity through its scoped inbox; this callback only supplies presentation data.
pub(crate) type RecoveryObserver<'a> =
    &'a (dyn Fn(crate::synchronization::SynchronizationItem) + Send + Sync);
/// Executes scoped decisions and reconciles durable intents without blind replay.
pub(crate) trait Operator: Send + Sync {
    fn record_conflict<'a>(
        &'a self,
        _file: &'a crate::detectors::File,
        _reason: String,
    ) -> Pin<Box<dyn Future<Output = Result<(), OperatorError>> + Send + 'a>> {
        Box::pin(async { Err(OperatorError::new(OperatorErrorKind::UnsupportedOperation)) })
    }
    fn recover_with<'a>(&'a self, checking: RecoveryObserver<'a>) -> RecoveryFuture<'a>;
    #[cfg(test)]
    fn recover(&self) -> RecoveryFuture<'_> {
        self.recover_with(&|_| {})
    }
    fn execute<'a>(&'a self, request: ExecuteOperationRequest) -> OperationFuture<'a>;
    fn execute_controlled<'a>(
        &'a self,
        request: ExecuteOperationRequest,
        _guard: crate::orchestrator::observations::Guard,
    ) -> OperationFuture<'a> {
        self.execute(request)
    }
}
/// Dispatches exclusively by the provider of the configured account.
pub(crate) trait OperatorFactory: Send + Sync {
    fn create(&self, config: OperatorConfig) -> Result<Box<dyn Operator>, OperatorError>;
}
/// Provider specialization; local filesystem execution remains owned by Operations.
///
/// Implementations report through the private `activity::Span` contract within the calling
/// execution future. Reporting is optional and has no bearing on dispatch or return values.
pub(super) trait RemoteExecutor: Send + Sync {
    fn reconcile<'a>(
        &'a self,
        _: &'a OperatorConfig,
        _: &'a crate::inventory::models::RecoveryRecord,
        _: &'a Filesystem,
    ) -> Pin<Box<dyn Future<Output = RecoveryAssessment> + Send + 'a>> {
        Box::pin(async {
            RecoveryAssessment::unknown(crate::inventory::models::RecoveryIssue::UnsupportedAction)
        })
    }
    /// Continue a durable initial-upload intent after current source/destination validation.
    /// Missing or expired sessions may be replaced only under the reserved remote identity,
    /// with a durable checkpoint before sending bytes.
    fn resume_upload<'a>(
        &'a self,
        _: &'a OperatorConfig,
        _: &'a crate::inventory::models::RecoveryRecord,
        _: &'a Filesystem,
        _: &'a dyn ExecutionJournal,
    ) -> Pin<Box<dyn Future<Output = RecoveryAssessment> + Send + 'a>> {
        Box::pin(async {
            RecoveryAssessment::unknown(crate::inventory::models::RecoveryIssue::TransferIncomplete)
        })
    }
    /// Reserve a recoverable remote create identity before committing dispatch intent.
    fn reserve<'a>(
        &'a self,
        _: &'a OperatorConfig,
        request: &'a ExecuteOperationRequest,
    ) -> Pin<Box<dyn Future<Output = Result<Option<RemoteId>, OperatorError>> + Send + 'a>> {
        Box::pin(async move {
            if matches!(
                request.operation.action,
                OperationAction::Upload | OperationAction::CreateRemoteDirectory
            ) {
                Err(OperatorError::new(OperatorErrorKind::UnsupportedOperation))
            } else {
                Ok(None)
            }
        })
    }
    fn execute<'a>(
        &'a self,
        config: &'a OperatorConfig,
        request: &'a ExecuteOperationRequest,
        filesystem: &'a Filesystem,
        journal: Option<&'a dyn ExecutionJournal>,
    ) -> EffectFuture<'a>;
}
