//! Engine-owned source tasks. Only normalized observations enter the Context facade.
use super::{
    activity::{
        ActivityGuard, ActivityPublisher, ActivitySession, Details, Origin, Phase, Progress,
        ScanProgress, ScanState, ScanUpdate, Source, State, Unit, Wait,
    },
    observation::models::{CaptureEntries, ScopeCapture},
    observation::{
        local::LocalObserver,
        remote::{activity::RemoteActivity, interfaces::*, models::*},
        scanner::{ScanError, Scanner},
        Observation, ObservationCoverage,
    },
    Detectors,
};
use crate::{
    accounts::{Accounts, AcquireSessionRequest},
    activity::CorrelationReference,
    models::*,
    orchestrator::{OrchestratorConfig, OrchestratorHandle},
    providers::google::{
        observation::{GoogleObserverProvider, GoogleObserverSession},
        GoogleDriveClient,
    },
    synchronization::{SynchronizationIssue, SynchronizationIssueKind, SynchronizationWait},
};
use std::{
    future::{poll_fn, Future},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{sync::RwLock, task::JoinHandle};
/// Stopping cancels collection and queue admission before waiting for active Operations.
pub(crate) struct SourceTasks {
    cancel: CancellationToken,
    tasks: Mutex<Vec<JoinHandle<()>>>,
}
impl Drop for SourceTasks {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}
impl SourceTasks {
    pub(crate) async fn stop(&self) {
        self.cancel.cancel();
        let tasks = self.tasks.lock().unwrap().drain(..).collect::<Vec<_>>();
        for task in tasks {
            let _ = task.await;
        }
    }
}
/// Starts separate read-only local and remote loops on the Engine executor.
pub(crate) fn start(
    config: OrchestratorConfig,
    detectors: Arc<Detectors>,
    orchestrator: Arc<OrchestratorHandle>,
    accounts: Accounts,
    client: GoogleDriveClient,
    ownership: Arc<RwLock<()>>,
) -> SourceTasks {
    let cancel = CancellationToken::new();
    let local_session = detectors.activities.open(Source::Local);
    let remote_session = detectors.activities.open(Source::Remote);
    let worker = Arc::new(SourceWorker {
        config,
        detectors,
        handle: orchestrator,
        cancel: cancel.clone(),
        local: local_session.publisher(),
        remote: remote_session.publisher(),
        local_mailbox: tokio::sync::watch::channel(Mailbox::default()).0,
        remote_mailbox: tokio::sync::watch::channel(Mailbox::default()).0,
    });
    let local_delivery = supervise_delivery(
        tokio::spawn(delivery_loop(
            worker.clone(),
            Source::Local,
            worker.local_mailbox.subscribe(),
        )),
        worker.clone(),
        Source::Local,
    );
    let remote_delivery = supervise_delivery(
        tokio::spawn(delivery_loop(
            worker.clone(),
            Source::Remote,
            worker.remote_mailbox.subscribe(),
        )),
        worker.clone(),
        Source::Remote,
    );
    let local_worker = tokio::spawn(local(worker.clone()));
    let remote_worker = tokio::spawn(remote(worker.clone(), accounts, client, ownership));
    let local = supervise(local_worker, worker.clone(), Source::Local, local_session);
    let remote = supervise(remote_worker, worker, Source::Remote, remote_session);
    SourceTasks {
        cancel,
        tasks: Mutex::new(vec![local, remote, local_delivery, remote_delivery]),
    }
}
struct SourceWorker {
    config: OrchestratorConfig,
    detectors: Arc<Detectors>,
    handle: Arc<OrchestratorHandle>,
    cancel: CancellationToken,
    local: ActivityPublisher,
    remote: ActivityPublisher,
    local_mailbox: tokio::sync::watch::Sender<Mailbox>,
    remote_mailbox: tokio::sync::watch::Sender<Mailbox>,
}

impl SourceWorker {
    fn publisher(&self, source: Source) -> &ActivityPublisher {
        match source {
            Source::Local => &self.local,
            Source::Remote => &self.remote,
        }
    }

    fn begin(&self, source: Source, phase: Phase, state: State) -> ActivityGuard {
        self.publisher(source)
            .begin(source.origin(), None, phase, state, Details::default())
    }

    fn scan_state(&self, source: Source, state: ScanState, items: Option<u64>) {
        self.publisher(source).scan(ScanUpdate::State(state, items));
    }

    fn mailbox(&self, source: Source) -> &tokio::sync::watch::Sender<Mailbox> {
        match source {
            Source::Local => &self.local_mailbox,
            Source::Remote => &self.remote_mailbox,
        }
    }
    async fn health(&self, source: Source, scanning: bool, problem: bool) {
        self.scan_state(
            source,
            if scanning {
                ScanState::Reading
            } else if problem {
                ScanState::RetryScheduled
            } else {
                ScanState::Complete
            },
            None,
        );
        self.mailbox(source).send_modify(|m| {
            m.scanning = scanning;
            m.problem = problem;
        });
    }

    async fn failed(&self, source: Source) {
        self.scan_state(source, ScanState::Failed, None);
        report_failure(&self.handle, source, &self.cancel).await;
    }
}

fn supervise_delivery(
    task: JoinHandle<()>,
    worker: Arc<SourceWorker>,
    source: Source,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let _ = task.await;
        if !worker.cancel.is_cancelled() && !worker.handle.is_finished() {
            report_failure(&worker.handle, source, &worker.cancel).await;
        }
    })
}

fn supervise(
    task: JoinHandle<()>,
    worker: Arc<SourceWorker>,
    source: Source,
    session: ActivitySession,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let unexpected = task.await.is_err() && !worker.cancel.is_cancelled();
        if unexpected {
            session.fail();
        }
        drop(session);
        if unexpected {
            report_failure(&worker.handle, source, &worker.cancel).await;
        }
    })
}

async fn report_failure(handle: &OrchestratorHandle, source: Source, cancel: &CancellationToken) {
    tokio::select! {biased;_=cancelled(cancel)=>{},_=handle.source_status(source,false,Some(SynchronizationIssue {kind:SynchronizationIssueKind::WorkerFailed,retryable:false}))=>{}}
}
fn issue(source: Source) -> SynchronizationIssue {
    SynchronizationIssue {
        kind: SynchronizationIssueKind::DeferredFor(match source {
            Source::Local => SynchronizationWait::LocalObservation,
            Source::Remote => SynchronizationWait::RemoteObservation,
        }),
        retryable: true,
    }
}
/// Coalesced full captures keep collection independent of a busy functional queue. A
/// skipped generation is replaced by newer complete evidence, never replayed as old events.
#[derive(Clone, Default)]
struct Mailbox {
    capture: Option<ScopeCapture>,
    scanning: bool,
    problem: bool,
}
async fn delivery_loop(
    worker: Arc<SourceWorker>,
    source: Source,
    mut input: tokio::sync::watch::Receiver<Mailbox>,
) {
    let mut delivered = 0;
    while !worker.cancel.is_cancelled() && !worker.handle.is_finished() {
        tokio::select! { biased;
            _ = cancelled(&worker.cancel) => break,
            changed = input.changed() => if changed.is_err() { break; },
        }
        let next = input.borrow_and_update().clone();
        tokio::select! { biased;
            _ = cancelled(&worker.cancel) => break,
            result = worker.handle.source_status(source, next.scanning, next.problem.then(|| issue(source))) => if result.is_err() { break; },
        }
        if let Some(capture) = next.capture.filter(|c| c.generation > delivered) {
            delivered = capture.generation;
            let activity = worker.begin(source, Phase::Deliver, State::Running);
            if !deliver_now(
                &worker,
                vec![Observation::Capture(Box::new(capture))],
                &activity,
            )
            .await
            {
                break;
            }
            activity.finish(State::Complete);
        }
    }
}
async fn deliver(
    worker: &SourceWorker,
    observations: Vec<Observation>,
    _round: &ActivityGuard,
) -> bool {
    for observation in observations {
        let Observation::Capture(capture) = observation else {
            return false;
        };
        worker.handle.observations.capture(&capture);
        let source = match &capture.entries {
            CaptureEntries::Local(_) => Source::Local,
            CaptureEntries::Remote(_) => Source::Remote,
        };
        worker
            .mailbox(source)
            .send_modify(|m| m.capture = Some((*capture).clone()));
    }
    !worker.cancel.is_cancelled() && !worker.handle.is_finished()
}

async fn deliver_now(
    worker: &SourceWorker,
    observations: Vec<Observation>,
    round: &ActivityGuard,
) -> bool {
    let SourceWorker {
        detectors,
        handle,
        cancel,
        ..
    } = worker;
    let total = observations.len();
    let delivery = round.child(
        Phase::Deliver,
        State::Running,
        Details::count(Progress::new(Unit::Observations, 0, Some(total))),
    );
    for (received, observation) in observations.into_iter().enumerate() {
        delivery.report(|| {
            Details::count(Progress::new(Unit::Observations, received + 1, Some(total)))
        });
        if cancel.is_cancelled() || handle.is_finished() {
            return false;
        }
        let capture = match &observation {
            Observation::Capture(capture) => {
                let source = match &capture.entries {
                    CaptureEntries::Local(_) => Source::Local,
                    CaptureEntries::Remote(_) => Source::Remote,
                };
                let complete_epoch = (capture.coverage == ObservationCoverage::Complete)
                    .then_some(capture.collect_epoch);
                let retained_paths = match &capture.entries {
                    CaptureEntries::Local(entries) => entries
                        .iter()
                        .filter_map(|entry| entry.path.clone())
                        .collect(),
                    CaptureEntries::Remote(_) => Default::default(),
                };
                Some(crate::orchestrator::pending::CompletedRound {
                    retained_items: Default::default(),
                    source,
                    epoch: complete_epoch,
                    retained_paths,
                })
            }
            _ => None,
        };
        let files = match detectors
            .clone()
            .contextualize_batch(observation, Some(&delivery))
            .await
        {
            Ok(file) => file,
            Err(_) => {
                delivery.finish(State::Failed);
                worker.health(Source::Local, false, true).await;
                worker.health(Source::Remote, false, true).await;
                return true;
            }
        };
        let mut capture = capture;
        if let Some(round) = &mut capture {
            round.retained_items = files
                .iter()
                .map(|file| crate::SynchronizationItem {
                    item_id: file.identity.item_id.clone(),
                    remote_id: file.identity.remote_id.clone(),
                    local_path: file.local.path.clone(),
                    display_name: None,
                })
                .collect();
            if round.source == Source::Local {
                for file in &files {
                    if file.identity.item_id.is_some() {
                        round.retained_paths.extend(file.local.path.clone());
                        round.retained_paths.extend(
                            file.baseline
                                .local
                                .as_ref()
                                .and_then(|local| local.path.clone()),
                        );
                    }
                }
            }
            let source = round.source;
            let complete_epoch = round.epoch;
            tokio::select! {
                biased;
                _ = cancelled(cancel) => return false,
                result = handle.source_capture(source, complete_epoch) => {
                    if result.is_err() {
                        return false;
                    }
                }
            }
        }
        if !deliver_files(handle, files, cancel, &delivery).await {
            return false;
        }
        if let Some(round) = capture {
            tokio::select! {
                biased;
                _ = cancelled(cancel) => return false,
                result = handle.complete_round(round) => { if result.is_err() { return false; } }
            }
        }
    }
    delivery.transition(State::Running, || {
        Details::count(Progress::new(Unit::Observations, total, Some(total)))
    });
    delivery.finish(State::Complete);
    true
}

async fn deliver_files(
    handle: &OrchestratorHandle,
    mut files: Vec<super::context::File>,
    cancel: &CancellationToken,
    delivery: &ActivityGuard,
) -> bool {
    // Stable ordering keeps each finite capture ordered within both classes.
    // The worker still validates evidence and enforces conflict ordering/fairness.
    files.sort_by_cached_key(|file| !handle.requested(file.identity.item_id.as_ref()));
    let total = files.len();
    let progress = |sent| Details::count(Progress::new(Unit::Files, sent, Some(total)));
    let batch = delivery.child(Phase::Deliver, State::Running, progress(0));
    let correlation = batch.reference().map(CorrelationReference);
    for (sent, file) in files.into_iter().enumerate() {
        let submit = track_admission(handle.submit_correlated(file, correlation.clone()), || {
            batch.transition(State::Waiting(Wait::Queue), || progress(sent));
        });
        let (result, waited) = tokio::select! {
            biased;
            _ = cancelled(cancel) => return false,
            result = submit => result,
        };
        if result.is_err() {
            batch.finish(State::Failed);
            return false;
        }
        if waited {
            batch.transition(State::Running, || progress(sent + 1));
        } else {
            batch.report(|| progress(sent + 1));
        }
    }
    batch.transition(State::Running, || progress(total));
    batch.finish(State::Complete);
    true
}
async fn track_admission<T>(request: impl Future<Output = T>, on_wait: impl FnOnce()) -> (T, bool) {
    let mut request = std::pin::pin!(request);
    let mut on_wait = Some(on_wait);
    let result = poll_fn(|cx| {
        let result = request.as_mut().poll(cx);
        if result.is_pending() {
            if let Some(wait) = on_wait.take() {
                wait();
            }
        }
        result
    })
    .await;
    (result, on_wait.is_none())
}

async fn sleep(duration: Duration, cancel: &CancellationToken) {
    tokio::select! {_=cancelled(cancel)=>{},_=tokio::time::sleep(duration)=>{}}
}
async fn local(worker: Arc<SourceWorker>) {
    let SourceWorker {
        config,
        handle,
        cancel,
        local,
        ..
    } = worker.as_ref();
    let mut observer: Option<Arc<Mutex<LocalObserver>>> = None;
    let mut initial = true;
    let mut generation = 0;
    while !cancel.is_cancelled() && !handle.is_finished() {
        let activity = worker.begin(Source::Local, Phase::Prepare, State::Running);
        let epoch = handle.collection_epoch();
        if observer.is_none() {
            let path = config.roots.local_root.clone();
            let root_id = config.sync_root_id.clone();
            let provider = config.provider_id.clone();
            let initialization = activity.child(
                Phase::Initialize,
                State::Waiting(Wait::Worker),
                Details::default(),
            );
            let scanner = tokio::task::spawn_blocking(move || {
                initialization.transition(State::Running, Details::default);
                let result = Scanner::open(path, root_id, &provider);
                initialization.finish(if result.is_ok() {
                    State::Complete
                } else {
                    State::Failed
                });
                result
            })
            .await;
            if let Ok(Ok(scanner)) = scanner {
                observer = Some(Arc::new(Mutex::new(LocalObserver::new(scanner))));
            }
        }
        let Some(current) = observer.clone() else {
            worker.health(Source::Local, false, true).await;
            generation += 1;
            if !deliver(
                &worker,
                vec![capture(
                    config,
                    generation,
                    epoch,
                    ObservationCoverage::Unavailable,
                    CaptureEntries::Local(Vec::new()),
                )],
                &activity,
            )
            .await
            {
                break;
            }
            let wait = activity.child(Phase::Idle, State::Waiting(Wait::Retry), Details::default());
            sleep(Duration::from_secs(2), cancel).await;
            wait.finish(if cancel.is_cancelled() {
                State::Cancelled
            } else {
                State::Complete
            });
            activity.finish(State::Failed);
            continue;
        };
        if initial {
            worker.health(Source::Local, true, true).await;
        }
        local.scan(ScanUpdate::Progress(ScanProgress {
            path: Some(Path::new()),
            items: 0,
            pages: 0,
        }));
        let token = cancel.clone();
        let observing = activity.child(
            Phase::Observe,
            State::Waiting(Wait::Worker),
            Details::default(),
        );
        let round = tokio::task::spawn_blocking(move || {
            let mut observer = current.lock().unwrap();
            observing.transition(State::Running, Details::default);
            match observer.poll(&token, Some(&observing)) {
                Ok((_, coverage)) => {
                    let snapshot = observer.snapshot(&observing);
                    observing.transition(State::Running, || {
                        Details::count(Progress::new(
                            Unit::Observations,
                            snapshot.len(),
                            Some(snapshot.len()),
                        ))
                    });
                    observing.finish(State::Complete);
                    Ok((snapshot, coverage, observer.progress()))
                }
                Err(error) => {
                    let unavailable = observer.unavailable(Some(&observing));
                    observing.finish(if matches!(error, ScanError::Cancelled) {
                        State::Cancelled
                    } else {
                        State::Failed
                    });
                    Err((error, unavailable))
                }
            }
        })
        .await;
        generation += 1;
        match round {
            Ok(Ok((observations, coverage, progress))) => {
                // Retain the final scan totals on the source action during delivery
                // and idle; the completed traversal child can vanish between UI frames.
                activity.transition(State::Running, || progress);
                worker.scan_state(
                    Source::Local,
                    if coverage == ObservationCoverage::Complete {
                        ScanState::Complete
                    } else {
                        ScanState::RetryScheduled
                    },
                    Some(observations.len() as u64),
                );
                worker
                    .health(
                        Source::Local,
                        false,
                        coverage != ObservationCoverage::Complete,
                    )
                    .await;
                if !deliver(
                    &worker,
                    vec![capture(
                        config,
                        generation,
                        epoch,
                        coverage,
                        CaptureEntries::Local(observations),
                    )],
                    &activity,
                )
                .await
                {
                    break;
                }
                initial = false;
            }
            Ok(Err((ScanError::Cancelled, _))) => break,
            Ok(Err((_, _))) => {
                observer = None;
                initial = true;
                worker.health(Source::Local, false, true).await;
                if !deliver(
                    &worker,
                    vec![capture(
                        config,
                        generation,
                        epoch,
                        ObservationCoverage::Unavailable,
                        CaptureEntries::Local(Vec::new()),
                    )],
                    &activity,
                )
                .await
                {
                    break;
                }
                worker.health(Source::Local, false, true).await;
            }
            Err(_) => {
                worker.health(Source::Local, false, true).await;
                break;
            }
        }
        let event_fd = observer
            .as_ref()
            .and_then(|observer| observer.lock().ok()?.event_fd())
            .and_then(|fd| {
                // AsyncFd owns this duplicate and its raw descriptor stays valid until drop.
                unsafe {
                    tokio::io::unix::AsyncFd::register_with_interest(
                        fd,
                        tokio::io::Interest::READABLE,
                    )
                    .ok()
                }
            });
        let waiting = activity.child(
            Phase::Idle,
            State::Waiting(Wait::Refresh),
            Details::default(),
        );
        tokio::select! {
            _ = cancelled(cancel) => {},
            _ = handle.local_refresh() => {},
            _ = async {
                match &event_fd {
                    Some(fd) => { let _ = fd.readable().await; }
                    None => std::future::pending::<()>().await,
                }
            } => {},
            _ = tokio::time::sleep(Duration::from_secs(2)) => {},
        }
        waiting.finish(if cancel.is_cancelled() {
            State::Cancelled
        } else {
            State::Complete
        });
        activity.finish(if cancel.is_cancelled() {
            State::Cancelled
        } else {
            State::Complete
        });
    }
    if !cancel.is_cancelled() && !handle.is_finished() {
        worker.failed(Source::Local).await;
    }
}
async fn remote(
    worker: Arc<SourceWorker>,
    accounts: Accounts,
    client: GoogleDriveClient,
    ownership: Arc<RwLock<()>>,
) {
    let SourceWorker {
        config,
        detectors,
        handle,
        cancel,
        ..
    } = worker.as_ref();
    let initialization = worker.begin(Source::Remote, Phase::Initialize, State::Running);
    let mut factory = ProviderRemoteObserverFactory::new();
    factory.register(
        ProviderId("google".into()),
        Arc::new(GoogleObserverProvider { client }),
    );
    let observer = match factory.create(RemoteObserverConfig {
        account_id: config.roots.account_id.clone(),
        provider_id: config.provider_id.clone(),
        sync_root_id: config.sync_root_id.clone(),
        remote_root_id: config.roots.remote_root_id.clone(),
    }) {
        Ok(observer) => observer,
        Err(_) => {
            initialization.finish(State::Failed);
            worker.health(Source::Remote, false, true).await;
            return;
        }
    };
    initialization.finish(State::Complete);
    let mut mode = RemoteObserveMode::Initial;
    let mut invalidated = false;
    let mut generation = 0;
    let mut collection_epoch = None;
    let mut collection: Option<ActivityGuard> = None;
    while !cancel.is_cancelled() && !handle.is_finished() {
        let activity = worker.begin(Source::Remote, Phase::Prepare, State::Running);
        if matches!(
            mode,
            RemoteObserveMode::Initial | RemoteObserveMode::Recovery
        ) {
            worker.health(Source::Remote, true, true).await;
        }
        // A paginated traversal may have started before a concurrent operation. Keep
        // the original epoch until every page has been collected or the round fails.
        let epoch = *collection_epoch.get_or_insert_with(|| handle.collection_epoch());
        worker.scan_state(Source::Remote, ScanState::Reading, None);
        let collecting = collection
            .get_or_insert_with(|| worker.begin(Source::Remote, Phase::Collect, State::Running));
        collecting.set_state(State::Running);
        let observing = collecting.child(
            Phase::Observe,
            State::Waiting(Wait::Worker),
            Details::default(),
        );
        let round = async {
            let scoped = detectors.clone();
            let listing = observing.child_from(
                Origin::Shared,
                Phase::ReadInventory,
                State::Waiting(Wait::Worker),
                Details::default(),
            );
            let known_remote_ids =
                tokio::task::spawn_blocking(move || scoped.known_remote_ids(listing))
                    .await
                    .map_err(|_| RemoteObserverError::Unavailable)?
                    .map_err(|_| RemoteObserverError::Unavailable)?;
            observing.transition(State::Waiting(Wait::Ownership), Details::default);
            let _lease = tokio::select! {biased;_=cancelled(cancel)=>return Err(RemoteObserverError::Cancelled),lease=ownership.clone().read_owned()=>lease};
            observing.transition(State::Waiting(Wait::Authorization), Details::default);
            let session = accounts
                .acquire_session(AcquireSessionRequest {
                    account_id: config.roots.account_id.clone(),
                })
                .await
                .map_err(|_| RemoteObserverError::AuthorizationRequired)?;
            let session = GoogleObserverSession {
                account_id: config.roots.account_id.clone(),
                provider_id: config.provider_id.clone(),
                session: session.session.google().clone(),
            };
            observing.transition(State::Running, Details::default);
            observer
                .observe(
                    RemoteObserveRequest {
                        content_required: detectors
                            .content_required()
                            .map_err(|_| RemoteObserverError::Unavailable)?,
                        scope: RemoteScope {
                            account_id: config.roots.account_id.clone(),
                            provider_id: config.provider_id.clone(),
                            sync_root_id: config.sync_root_id.clone(),
                            remote_root_id: config.roots.remote_root_id.clone(),
                        },
                        mode,
                        known_remote_ids,
                        page_budget: Some(16),
                    },
                    &session,
                    cancel,
                    RemoteActivity::new(collecting),
                )
                .await
        };
        // Session acquisition can commit refreshed credentials: retain the ownership lease
        // and await its real completion before allowing a disconnect to remove the account.
        let result = {
            let _sample = crate::performance::Sample::begin(match mode {
                RemoteObserveMode::Initial | RemoteObserveMode::Recovery => {
                    "remote_full_mode_round"
                }
                RemoteObserveMode::Incremental => "remote_incremental_mode_round",
            });
            round.await
        };
        if let Ok(result) = &result {
            let count = result.observations.len();
            observing.transition(State::Running, || {
                Details::count(Progress::new(Unit::Observations, count, Some(count)))
            });
        }
        observing.finish(match result {
            Ok(_) => State::Complete,
            Err(RemoteObserverError::Cancelled) => State::Cancelled,
            Err(_) => State::Failed,
        });
        generation += 1;
        let delay = match result {
            Ok(result) => {
                let complete = result.coverage == ObservationCoverage::Complete && !result.has_more;
                if complete {
                    if let Some(collection) = collection.take() {
                        collection.finish(State::Complete);
                    }
                    worker.scan_state(
                        Source::Remote,
                        ScanState::Complete,
                        Some(result.observations.len() as u64),
                    );
                }
                // A paginated round owns its partial data until it can publish a complete scope.
                worker
                    .health(Source::Remote, result.has_more, !complete)
                    .await;
                mode = RemoteObserveMode::Incremental;
                if complete {
                    collection_epoch = None;
                    if !deliver(
                        &worker,
                        vec![capture(
                            config,
                            generation,
                            epoch,
                            result.coverage,
                            CaptureEntries::Remote(result.observations),
                        )],
                        &activity,
                    )
                    .await
                    {
                        break;
                    }
                    invalidated = false;
                    if handle.collection_epoch() > epoch {
                        Duration::ZERO
                    } else {
                        Duration::from_secs(15)
                    }
                } else {
                    if let Some(collection) = &collection {
                        collection.set_state(State::Waiting(Wait::Continuation));
                    }
                    Duration::from_millis(50)
                }
            }
            Err(RemoteObserverError::Cancelled) => break,
            Err(_) => {
                if let Some(collection) = collection.take() {
                    collection.finish(State::Failed);
                }
                collection_epoch = None;
                worker.health(Source::Remote, false, true).await;
                if !invalidated {
                    if !deliver(
                        &worker,
                        vec![capture(
                            config,
                            generation,
                            epoch,
                            ObservationCoverage::Unavailable,
                            CaptureEntries::Remote(Vec::new()),
                        )],
                        &activity,
                    )
                    .await
                    {
                        break;
                    }
                    invalidated = true;
                }
                worker.health(Source::Remote, false, true).await;
                mode = RemoteObserveMode::Recovery;
                Duration::from_secs(15)
            }
        };
        let reason = if mode == RemoteObserveMode::Recovery {
            Wait::Retry
        } else {
            Wait::Refresh
        };
        let waiting = activity.child(Phase::Idle, State::Waiting(reason), Details::default());
        tokio::select! {
            _ = cancelled(cancel) => {},
            _ = handle.remote_refresh() => {},
            _ = tokio::time::sleep(delay) => {},
        }
        waiting.finish(if cancel.is_cancelled() {
            State::Cancelled
        } else {
            State::Complete
        });
        activity.finish(if cancel.is_cancelled() {
            State::Cancelled
        } else {
            State::Complete
        });
    }
    if !cancel.is_cancelled() && !handle.is_finished() {
        worker.failed(Source::Remote).await;
    }
}

fn capture(
    config: &OrchestratorConfig,
    generation: u64,
    collect_epoch: u64,
    coverage: ObservationCoverage,
    entries: CaptureEntries,
) -> Observation {
    Observation::Capture(Box::new(ScopeCapture {
        account_id: config.roots.account_id.clone(),
        provider_id: config.provider_id.clone(),
        sync_root_id: config.sync_root_id.clone(),
        local_root: config.roots.local_root.clone(),
        remote_root_id: config.roots.remote_root_id.clone(),
        generation,
        collect_epoch,
        coverage,
        observed_at: super::observation::scanner::now(),
        entries,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detectors::activity::{ActivityChannel, Scope};

    #[tokio::test]
    async fn delivery_reports_real_queue_backpressure_and_cancellation_drops_admission() {
        let channel = ActivityChannel::with_diagnostics(
            Scope {
                account: AccountId("account".into()),
                root: SyncRootId("root".into()),
            },
            true,
        );
        let session = channel.open(Source::Local);
        let batch = session.publisher().begin(
            Source::Local.origin(),
            None,
            Phase::Deliver,
            State::Running,
            Details::default(),
        );
        let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
        sender.try_send("already queued").unwrap();
        let mut admission = Box::pin(track_admission(sender.send("pending"), || {
            batch.transition(State::Waiting(Wait::Queue), || {
                Details::count(Progress::new(Unit::Files, 1, Some(2)))
            });
        }));
        tokio::select! {
            biased;
            _ = &mut admission => panic!("full queue unexpectedly admitted work"),
            _ = std::future::ready(()) => {},
        }
        let active = channel.inbox().current().pop().unwrap();
        assert_eq!(active.state, State::Waiting(Wait::Queue));
        assert_eq!(active.details.progress[0].unwrap().completed, 1);
        assert_eq!(active.details.progress[0].unwrap().total, Some(2));

        drop(admission);
        drop(batch);
        assert_eq!(receiver.recv().await, Some("already queued"));
        assert!(receiver.try_recv().is_err());
        assert!(channel.inbox().current().is_empty());
        let log = channel.inbox().test_diagnostics();
        assert!(log.contains("event=Transition state=Waiting(Queue)"));
        assert!(log.contains("event=Finished state=Cancelled"));
    }
}
