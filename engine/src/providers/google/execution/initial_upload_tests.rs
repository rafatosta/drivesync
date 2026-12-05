//! Initial upload recovery exercises durable checkpoints and actual loopback request sequences.
use super::super::{
    tests::{request, setup, Sandbox},
    *,
};
use super::*;
use super::{
    recovery_tests::reopen,
    tests::{endpoint, metadata, operator, root},
};
use crate::inventory::models::*;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

struct Backend {
    google: GoogleOperator,
    interrupt: bool,
    reject_restart: bool,
}
struct Interrupt<'a>(&'a dyn ExecutionJournal);
impl ExecutionJournal for Interrupt<'_> {
    fn record(&self) -> RecoveryRecord {
        self.0.record()
    }
    fn checkpoint(&self, checkpoint: RecoveryCheckpoint) -> Result<(), OperatorError> {
        self.0.checkpoint(checkpoint.clone())?;
        if matches!(checkpoint, RecoveryCheckpoint::Transfer(t) if t.confirmed_offset == 262144) {
            return Err(filesystem::stale().uncertain());
        }
        Ok(())
    }
}
struct RejectRestart<'a>(&'a dyn ExecutionJournal);
impl ExecutionJournal for RejectRestart<'_> {
    fn record(&self) -> RecoveryRecord {
        self.0.record()
    }
    fn checkpoint(&self, checkpoint: RecoveryCheckpoint) -> Result<(), OperatorError> {
        if matches!(checkpoint, RecoveryCheckpoint::RestartTransfer(_)) {
            return Err(filesystem::stale().uncertain());
        }
        self.0.checkpoint(checkpoint)
    }
}
impl RemoteExecutor for Backend {
    fn reserve<'a>(
        &'a self,
        _: &'a OperatorConfig,
        _: &'a ExecuteOperationRequest,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Option<RemoteId>, OperatorError>> + Send + 'a>,
    > {
        Box::pin(async { Ok(Some(RemoteId("created".into()))) })
    }
    fn execute<'a>(
        &'a self,
        c: &'a OperatorConfig,
        r: &'a ExecuteOperationRequest,
        fs: &'a Filesystem,
        journal: Option<&'a dyn ExecutionJournal>,
    ) -> EffectFuture<'a> {
        Box::pin(async move {
            let wrapped = Interrupt(journal.unwrap());
            self.google
                .run_with_journal(
                    c,
                    r,
                    fs,
                    &GoogleSession::new("test", "synthetic"),
                    if self.interrupt {
                        Some(&wrapped)
                    } else {
                        journal
                    },
                )
                .await
        })
    }
    fn reconcile<'a>(
        &'a self,
        c: &'a OperatorConfig,
        r: &'a RecoveryRecord,
        fs: &'a Filesystem,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = RecoveryAssessment> + Send + 'a>> {
        Box::pin(async move {
            self.google
                .probe_recovery(c, r, fs, &GoogleSession::new("test", "synthetic"))
                .await
        })
    }
    fn resume_upload<'a>(
        &'a self,
        c: &'a OperatorConfig,
        r: &'a RecoveryRecord,
        fs: &'a Filesystem,
        journal: &'a dyn ExecutionJournal,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = RecoveryAssessment> + Send + 'a>> {
        Box::pin(async move {
            let reject = RejectRestart(journal);
            self.google
                .continue_upload(
                    c,
                    r,
                    fs,
                    if self.reject_restart {
                        &reject
                    } else {
                        journal
                    },
                    &GoogleSession::new("test", "synthetic"),
                )
                .await
        })
    }
}
fn upload_request(executor: &PersistingOperator) -> ExecuteOperationRequest {
    let mut r = request(executor, OperationAction::Upload);
    r.operation.remote_id = None;
    r.identity.remote_id = None;
    r.remote.id = None;
    r.remote.state = FileState::Absent;
    r.operation.name = Some("file".into());
    r.operation.parent_id = Some(RemoteId("remote-root".into()));
    r
}

#[tokio::test]
async fn upload_reopens_and_replaces_expired_sessions_with_the_same_reserved_id() {
    for case in [
        "resume",
        "settling",
        "expired",
        "expired-source-changed",
        "expired-collision",
        "expired-lost-final",
        "expired-checkpoint-failed",
        "source-changed",
        "change-during",
        "regressed",
        "lost-final",
        "collision",
    ] {
        let s = Sandbox::new();
        let mut executor = setup(&s);
        let content = "x".repeat(300000);
        std::fs::write(executor.config.local_root.join("file"), &content).unwrap();
        let address = Arc::new(Mutex::new(String::new()));
        let location = address.clone();
        let complete = Arc::new(AtomicBool::new(false));
        let state = complete.clone();
        let interrupted = Arc::new(AtomicBool::new(false));
        let resumed = interrupted.clone();
        let expected = content.clone();
        let source_path = executor.config.local_root.join("file");
        let starts = std::sync::atomic::AtomicUsize::new(0);
        let readbacks = std::sync::atomic::AtomicUsize::new(0);
        let server=endpoint(move |r| {
            let lower=r.to_ascii_lowercase();
            if r.starts_with("POST ") {
                let start = starts.fetch_add(1, Ordering::SeqCst);
                assert!(r.contains("created") && r.contains("drivesyncExecution") && r.contains("execution"));
                return (200,String::new(),vec![("Location".into(),format!("{}/upload/drive/v3/files?upload_id=session{start}",location.lock().unwrap()))]);
            }
            if r.starts_with("PUT ") {
                if lower.contains("content-range: bytes */") {
                    if case.starts_with("expired") {return (404,"{}".into(),vec![]);}
                    return (308,String::new(),vec![("Range".into(),if case=="regressed" {"bytes=0-131071"} else {"bytes=0-262143"}.into())]);
                }
                if lower.contains("content-range: bytes 0-262143/300000") {
                    assert!(r.ends_with(&expected[..262144]));
                    if case == "change-during" { std::fs::write(&source_path, b"mutated while sending").unwrap(); } resumed.store(true,Ordering::SeqCst);
                    return (308,String::new(),vec![("Range".into(),"bytes=0-262143".into())]);
                }
                assert!(lower.contains("content-range: bytes 262144-299999/300000"));
                assert!(r.ends_with(&expected[262144..])); state.store(true,Ordering::SeqCst);
                if matches!(case, "lost-final" | "expired-lost-final") { return (500,"{}".into(),vec![]); }
            }
            if r.contains("/files/remote-root?") { return (200,root(),vec![]); }
            if r.starts_with("GET ") && r.contains("/files?") {
                let collision=matches!(case, "collision" | "expired-collision") && resumed.load(Ordering::SeqCst);
                return (200,serde_json::json!({"files":if collision {vec![serde_json::json!({"id":"foreign"})]} else {vec![]},"incompleteSearch":false}).to_string(),vec![]);
            }
            if !state.load(Ordering::SeqCst) { return (404,"{}".into(),vec![]); }
            let mut meta:serde_json::Value=serde_json::from_str(&metadata("file","remote-root",1,&expected)).unwrap();
            if case == "settling" && r.starts_with("GET ") && readbacks.fetch_add(1, Ordering::SeqCst) == 0 { meta["sha256Checksum"] = serde_json::Value::Null; }
            meta["id"]="created".into();meta["appProperties"]=serde_json::json!({"drivesyncExecution":"execution"});
            (200,meta.to_string(),vec![])
        }).await;
        *address.lock().unwrap() = server.base.clone();
        executor.remote = Arc::new(Backend {
            google: operator(&s, server.client.clone()),
            interrupt: case != "lost-final",
            reject_restart: case == "expired-checkpoint-failed",
        });
        let r = upload_request(&executor);
        let execution_id = r.execution_id.clone();
        let inbox = activity::ActivityInbox::for_config(&executor.config);
        let result = inbox.observe(executor.execute(r)).await;
        let recorded = inbox.take_updates();
        let transfer = recorded
            .iter()
            .rev()
            .find(|r| r.phase == Phase::Upload && matches!(r.state, State::Finished(_)))
            .unwrap();
        let Some(Progress::Bytes(bytes)) = transfer.progress else {
            panic!("missing upload progress")
        };
        assert_eq!(bytes.total, Some(300000));
        if case == "resume" {
            assert_eq!(
                (bytes.confirmed, bytes.submitted),
                (Some(262144), Some(262144))
            );
            assert_eq!(transfer.state, State::Finished(Outcome::Unconfirmed));
        } else if case == "lost-final" {
            assert_eq!(
                (bytes.confirmed, bytes.submitted),
                (Some(262144), Some(300000))
            );
        }
        let root = recorded.last().unwrap();
        assert_eq!(root.state, State::Finished(Outcome::Unconfirmed));
        assert_eq!(root.execution.id.as_ref(), Some(&execution_id));
        assert_eq!(result.status, OperationResultStatus::Unconfirmed, "{case}");
        assert!(interrupted.load(Ordering::SeqCst));
        if matches!(case, "source-changed" | "expired-source-changed") {
            std::fs::write(
                executor.config.local_root.join("file"),
                b"changed and preserved",
            )
            .unwrap();
        }
        let reopened = reopen(&s, executor);
        if case == "expired" {
            let snapshot = reopened
                .inventory
                .enumerate(InventoryScopeQuery {
                    account_id: reopened.config.account_id.clone(),
                    sync_root_id: reopened.config.sync_root_id.clone(),
                })
                .unwrap()
                .into_iter()
                .find(|row| !row.pending_operations.is_empty())
                .unwrap();
            for checkpoint in [
                RecoveryCheckpoint::RestartTransfer(TransferReference {
                    session_uri: "https://invalid.test/replacement".into(),
                    total_bytes: 300001,
                    confirmed_offset: 0,
                }),
                RecoveryCheckpoint::RestartTransfer(TransferReference {
                    session_uri: "https://invalid.test/replacement".into(),
                    total_bytes: 300000,
                    confirmed_offset: 1,
                }),
                RecoveryCheckpoint::Transfer(TransferReference {
                    session_uri: "https://invalid.test/replacement".into(),
                    total_bytes: 300000,
                    confirmed_offset: 0,
                }),
            ] {
                assert_eq!(
                    reopened
                        .inventory
                        .write(InventoryWrite {
                            operation_id: execution_id.clone(),
                            item_id: snapshot.identity.item_id.clone().unwrap(),
                            identity: snapshot.identity.clone(),
                            expected_revision: Some(snapshot.revision),
                            effect: PersistedEffect::RecoveryCheckpoint(checkpoint),
                            recorded_at: now(),
                        })
                        .status,
                    WriteStatus::Rejected
                );
            }
        }
        let recovered = inbox.observe(reopened.recover()).await.unwrap();
        let records = inbox.take_updates();
        let attempt = records
            .iter()
            .find(|r| {
                r.execution.id.as_ref() == Some(&execution_id)
                    && matches!(
                        r.execution.kind,
                        activity::Kind::RecoverItem(OperationAction::Upload)
                    )
                    && matches!(r.state, State::Finished(_))
                    && r.execution.display_item == Some(r.id)
            })
            .unwrap();
        if matches!(case, "resume" | "settling") {
            let progress: Vec<_> = records
                .iter()
                .filter_map(|r| match (r.phase, r.progress, r.state) {
                    (Phase::Upload, Some(Progress::Bytes(bytes)), _) => Some(bytes),
                    _ => None,
                })
                .collect();
            assert_eq!(progress.first().unwrap().confirmed, Some(262144));
            let last = progress.last().unwrap();
            assert_eq!(
                (last.confirmed, last.submitted_this_attempt),
                (Some(300000), Some(37856))
            );
        }
        assert_eq!(
            attempt.state,
            State::Finished(if let Some(issue) = recovered[0].assessment.issue {
                Outcome::Inconclusive(issue)
            } else {
                Outcome::Complete
            }),
            "{case}"
        );
        let rows = reopened
            .inventory
            .enumerate(InventoryScopeQuery {
                account_id: reopened.config.account_id.clone(),
                sync_root_id: reopened.config.sync_root_id.clone(),
            })
            .unwrap();
        if matches!(
            case,
            "resume" | "lost-final" | "settling" | "expired" | "expired-lost-final"
        ) {
            assert_eq!(
                recovered[0].assessment.outcome,
                ExecutionEffect::Applied,
                "{case}: {:?}; calls {:?}",
                recovered[0].assessment,
                server
                    .requests
                    .lock()
                    .unwrap()
                    .iter()
                    .map(|r| r.lines().take(1).collect::<Vec<_>>())
                    .collect::<Vec<_>>()
            );
            assert_eq!(rows[0].baseline.state, BaselineState::Synced);
            assert_eq!(
                rows[0].pending_operations[0].state,
                OperationState::Confirmed
            );
            assert!(reopened.recover().await.unwrap().is_empty());
        } else {
            assert_eq!(
                recovered[0].assessment.outcome,
                ExecutionEffect::Unknown,
                "{case}"
            );
            assert_eq!(rows[0].baseline.state, BaselineState::NeverSynced);
            assert!(rows[0].pending_operations[0]
                .recovery
                .as_ref()
                .unwrap()
                .transfer
                .is_some());
        }
        let calls = server.requests.lock().unwrap();
        assert_eq!(
            calls.iter().filter(|r| r.starts_with("POST ")).count(),
            if matches!(
                case,
                "expired" | "expired-lost-final" | "expired-checkpoint-failed"
            ) {
                2
            } else {
                1
            },
            "{case}"
        );
        assert_eq!(
            calls
                .iter()
                .filter(|r| r
                    .to_ascii_lowercase()
                    .contains("content-range: bytes 0-262143/300000"))
                .count(),
            if matches!(case, "expired" | "expired-lost-final") {
                2
            } else {
                1
            },
            "{case}"
        );
        assert_eq!(
            calls
                .iter()
                .filter(|r| r
                    .to_ascii_lowercase()
                    .contains("content-range: bytes 262144-299999/300000"))
                .count(),
            usize::from(matches!(
                case,
                "resume" | "lost-final" | "settling" | "expired" | "expired-lost-final"
            )),
            "{case}"
        );
    }
}

#[tokio::test]
async fn another_inventory_instance_cannot_dispatch_or_recover_an_active_account() {
    let s = Sandbox::new();
    let executor = setup(&s);
    let lease = executor.inventory.execution_lease().unwrap();
    let other = reopen(&s, executor);
    assert!(other.recover().await.is_err());
    let r = request(&other, OperationAction::CreateLocalDirectory);
    let result = other.execute(r.clone()).await;
    assert_eq!(result.status, OperationResultStatus::Skipped);
    assert!(!other.config.local_root.join("file").exists());
    drop(lease);
    assert_eq!(
        other.execute(r).await.status,
        OperationResultStatus::Succeeded
    );
}

#[tokio::test]
async fn a_remote_collision_prevents_upload_session_creation_and_preserves_the_source() {
    let s = Sandbox::new();
    let mut executor = setup(&s);
    std::fs::write(executor.config.local_root.join("file"), b"original source").unwrap();
    let server = endpoint(|r| {
        if r.contains("/files/remote-root?") {
            (200, root(), vec![])
        } else {
            (
                200,
                r#"{"files":[{"id":"foreign"}],"incompleteSearch":false}"#.into(),
                vec![],
            )
        }
    })
    .await;
    executor.remote = Arc::new(Backend {
        google: operator(&s, server.client.clone()),
        interrupt: false,
        reject_restart: false,
    });
    let r = upload_request(&executor);
    let result = executor.execute(r).await;
    assert_ne!(result.status, OperationResultStatus::Succeeded);
    assert_eq!(
        std::fs::read(executor.config.local_root.join("file")).unwrap(),
        b"original source"
    );
    assert!(server
        .requests
        .lock()
        .unwrap()
        .iter()
        .all(|r| r.starts_with("GET ")));
}

#[tokio::test]
async fn an_unrecorded_session_never_turns_failed_or_conflicting_reads_into_confirmation() {
    for status in [200, 403, 404, 503] {
        let s = Sandbox::new();
        let mut executor = setup(&s);
        let server = endpoint(move |r| {
            if r.contains("/files/remote-root?") {
                return (200, root(), vec![]);
            }
            if r.contains("/files?") {
                return (
                    200,
                    serde_json::json!({"files":[{"id":"foreign"}], "incompleteSearch":false})
                        .to_string(),
                    vec![],
                );
            }
            if status == 200 {
                let mut value: serde_json::Value =
                    serde_json::from_str(&metadata("file", "remote-root", 1, "original")).unwrap();
                value["id"] = "created".into();
                return (200, value.to_string(), vec![]);
            }
            (status, "{}".into(), vec![])
        })
        .await;
        executor.remote = Arc::new(Backend {
            google: operator(&s, server.client.clone()),
            interrupt: false,
            reject_restart: false,
        });
        let r = upload_request(&executor);
        let record = executor.prepare(&r).await.unwrap();
        assert!(record.transfer.is_none());
        recovery_tests::pending_record(&executor, &r, record, OperationState::Running);
        let result = executor.recover().await.unwrap();
        assert_eq!(
            result[0].assessment.outcome,
            ExecutionEffect::Unknown,
            "{status}"
        );
        assert!(
            server
                .requests
                .lock()
                .unwrap()
                .iter()
                .all(|r| r.starts_with("GET ")),
            "{status}"
        );
    }
}
