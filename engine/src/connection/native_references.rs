//! Browser activation is a read-only scoped Engine request, never a materialization demand.
use super::*;
use crate::models::{Evidence, Path};
use crate::synchronization::SynchronizationErrorKind;

impl Engine {
    /// Resolve a native reference through its active root and confirmed Inventory association.
    /// The result contains no credentials. The browser uses its own session and may refuse access.
    /// Previously confirmed references can be delegated while offline; this promises no web access.
    pub async fn native_reference_url(&self, path: Path) -> EngineResult<String> {
        let inner = self.inner.clone();
        self.runtime()
            .spawn(async move {
                let invalid =
                    || super::synchronization::error(SynchronizationErrorKind::InvalidObservation);
                if !path.is_absolute()
                    || path.components().any(|p| {
                        !matches!(
                            p,
                            std::path::Component::RootDir | std::path::Component::Normal(_)
                        )
                    })
                {
                    return Err(invalid());
                }
                let (account, relative, detectors, worker) = {
                    let sessions = inner.synchronizations.lock().await;
                    sessions
                        .iter()
                        .find_map(|(account, session)| {
                            (!session.orchestrator.stopping())
                                .then(|| {
                                    path.strip_prefix(
                                        &session.orchestrator.config().roots.local_root,
                                    )
                                    .ok()
                                })
                                .flatten()
                                .map(|relative| {
                                    (
                                        account.clone(),
                                        relative.to_owned(),
                                        session.detectors.clone(),
                                        session.orchestrator.clone(),
                                    )
                                })
                        })
                        .ok_or_else(invalid)?
                };
                let ownership = inner.ownership.account(&account);
                let _lease = ownership.gate.read().await;
                let accounts = inner.accounts.clone();
                let connected = tokio::task::spawn_blocking(move || {
                    accounts.get(GetAccountRequest {
                        account_id: account,
                    })
                })
                .await
                .map_err(|_| invalid())??
                .account
                .state
                    == AccountState::Connected;
                if !connected {
                    return Err(invalid());
                }
                worker.request_refresh();
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
                loop {
                    let scoped = detectors.clone();
                    let (_, stable, files) =
                        tokio::task::spawn_blocking(move || scoped.current_files())
                            .await
                            .map_err(|_| invalid())?
                            .map_err(|_| invalid())?;
                    if stable {
                        if let Some(file) = files
                            .into_iter()
                            .find(|f| f.local.path.as_ref() == Some(&relative))
                        {
                            let config = worker.config().clone();
                            // The path selected the account; descriptor account fields cannot redirect it.
                            if matches!(file.local.identity, Evidence::Known(_)) {
                                return tokio::task::spawn_blocking(move || {
                                    crate::orchestrator::native_reference_url(&config, &file)
                                })
                                .await
                                .map_err(|_| invalid())?
                                .map_err(|_| invalid());
                            }
                        }
                    }
                    if worker.stopping() || std::time::Instant::now() >= deadline {
                        return Err(invalid());
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                }
            })
            .await
            .map_err(|_| EngineError::new(EngineErrorKind::Internal))?
    }
}
