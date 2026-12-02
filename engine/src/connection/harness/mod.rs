//! Engine Test Harness: integrated, isolated scenarios against the real Engine.
//!
//! The harness composes the real Engine, Accounts, Google client, Detectors, Analyzer,
//! Orchestrator, Operations and Inventory. Only the outside world is simulated: a Drive
//! simulator behind loopback HTTP, a shared in-memory credential vault and temporary
//! directories. It lives under `connection` so it can reach the same private composition
//! seams as the connection tests, without widening any production visibility. It is
//! compiled for tests only. See `docs/ENGINE_TEST_HARNESS.md`.
pub(crate) mod drive;
mod invariants;
mod local;
mod report;
#[cfg(test)]
mod scenarios;

use super::*;
use crate::{
    accounts::tests::{use_shared_vault, FakeVault},
    sync_view::{AccountView, ActionKind, Convergence, Outcome},
    StartSynchronizationRequest, SynchronizationState,
};
use drive::{DriveSim, Entry, Remote};
pub(crate) use drive::{Endpoint, Fault, Gate};
pub(crate) use invariants::Violation;
pub(crate) use local::Local;
use std::{
    future::Future,
    os::unix::ffi::OsStrExt,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Upper bound for any condition wait. Waits end on observable events, never on elapsed time.
pub(crate) const TIMEOUT: Duration = Duration::from_secs(90);
/// Re-evaluation cadence of a wait whose wake-up source is the filesystem, which has no subscription.
const HEARTBEAT: Duration = Duration::from_millis(100);

/// How a synchronization worker is started; mirrors the public lifecycle entry points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Plain,
    InitialAssociation,
    TrashPropagation,
}

/// Initial local and remote content of one account, applied before the Engine starts.
#[derive(Default, Clone)]
pub(crate) struct Seed {
    local_dirs: Vec<String>,
    local_files: Vec<(String, Vec<u8>)>,
    remote_dirs: Vec<String>,
    remote_files: Vec<(String, Vec<u8>)>,
}
impl Seed {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn local_dir(mut self, path: &str) -> Self {
        self.local_dirs.push(path.into());
        self
    }
    pub fn local_file(mut self, path: &str, bytes: &[u8]) -> Self {
        self.local_files.push((path.into(), bytes.to_vec()));
        self
    }
    pub fn remote_dir(mut self, path: &str) -> Self {
        self.remote_dirs.push(path.into());
        self
    }
    pub fn remote_file(mut self, path: &str, bytes: &[u8]) -> Self {
        self.remote_files.push((path.into(), bytes.to_vec()));
        self
    }
}

pub(crate) struct Acct {
    pub label: String,
    /// Provider identity. Unique per harness: the writer lease is a host-wide exclusion by subject.
    pub subject: String,
    pub account: Account,
    pub local: Local,
    pub remote: Remote,
    pub remote_root: String,
}
impl Acct {
    pub fn request(&self) -> StartSynchronizationRequest {
        StartSynchronizationRequest {
            account_id: self.account.id.clone(),
            local_root: self.local.root.clone(),
            remote_root_id: crate::models::RemoteId(self.remote_root.clone()),
        }
    }
}

/// Scenario builder: declares accounts and their initial state, then launches the Engine.
pub(crate) struct Scenario {
    name: &'static str,
    accounts: Vec<(String, Seed)>,
}
impl Scenario {
    pub fn new(name: &'static str) -> Self {
        Self {
            name,
            accounts: Vec::new(),
        }
    }
    pub fn account(mut self, label: &str, seed: Seed) -> Self {
        self.accounts.push((label.into(), seed));
        self
    }
    /// Signs every account in, applies initial state and starts all workers in `mode`.
    pub async fn launch(self, mode: Mode) -> Harness {
        let mut harness = Harness::new(self.name).await;
        for (label, seed) in self.accounts {
            harness.add_account(&label, seed).await;
        }
        for label in harness.labels() {
            harness.start(&label, mode).await;
        }
        harness
    }
    /// Same as `launch`, without starting any worker.
    pub async fn prepare(self) -> Harness {
        let mut harness = Harness::new(self.name).await;
        for (label, seed) in self.accounts {
            harness.add_account(&label, seed).await;
        }
        harness
    }
}

pub(crate) struct Harness {
    name: &'static str,
    unique: String,
    pub directory: PathBuf,
    pub sim: DriveSim,
    vault: Arc<FakeVault>,
    pub engine: Engine,
    pub accounts: Vec<Acct>,
    trace: Arc<report::Trace>,
    recorders: Vec<tokio::task::JoinHandle<()>>,
    started: Vec<(String, Mode)>,
    passed: bool,
}

fn base() -> PathBuf {
    static BASE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    BASE.get_or_init(|| {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("drivesync-harness-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        path
    })
    .clone()
}

/// Runs a filesystem-trash scenario in a dedicated test process with private XDG and HOME paths.
pub(crate) async fn run_isolated_trash_test(
    test_name: &'static str,
    scenario: impl Future<Output = ()>,
) {
    const CHILD: &str = "DRIVESYNC_HARNESS_TRASH_CHILD";
    if std::env::var_os(CHILD).is_some() {
        scenario.await;
        return;
    }

    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let environment = std::env::temp_dir().join(format!(
        "drivesync-harness-trash-{}-{nanos}",
        std::process::id()
    ));
    let data_home = environment.join("data");
    let home = environment.join("home");
    std::fs::create_dir_all(&data_home).unwrap();
    std::fs::create_dir_all(&home).unwrap();

    let xdg_before = std::env::var_os("XDG_DATA_HOME");
    let home_before = std::env::var_os("HOME");
    let filter = test_name
        .strip_prefix(concat!(env!("CARGO_CRATE_NAME"), "::"))
        .unwrap_or(test_name);
    let status = Command::new(std::env::current_exe().expect("test executable path"))
        .arg("--exact")
        .arg(filter)
        .env(CHILD, "1")
        .env("XDG_DATA_HOME", &data_home)
        .env("HOME", &home)
        .status()
        .expect("isolated trash scenario starts");
    assert_eq!(std::env::var_os("XDG_DATA_HOME"), xdg_before);
    assert_eq!(std::env::var_os("HOME"), home_before);
    if status.success() {
        std::fs::remove_dir_all(environment).expect("successful scenario environment is removed");
    } else {
        panic!(
            "isolated scenario {test_name} failed; diagnostics retained at {}",
            environment.display()
        );
    }
}

/// Starts two identical trash scenarios at once, each with independent filesystem state.
pub(crate) async fn run_parallel_isolated_trash_tests(test_name: &'static str) {
    const CHILD: &str = "DRIVESYNC_HARNESS_TRASH_CHILD";
    let filter = test_name
        .strip_prefix(concat!(env!("CARGO_CRATE_NAME"), "::"))
        .unwrap_or(test_name);
    let executable = std::env::current_exe().expect("test executable path");
    let mut environments = Vec::new();
    let mut children = Vec::new();
    for index in 0..2 {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let environment = std::env::temp_dir().join(format!(
            "drivesync-harness-trash-{}-{nanos}-{index}",
            std::process::id()
        ));
        let data_home = environment.join("data");
        let home = environment.join("home");
        std::fs::create_dir_all(&data_home).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        environments.push(environment);
        children.push(
            Command::new(&executable)
                .arg("--exact")
                .arg(filter)
                .env(CHILD, "1")
                .env("XDG_DATA_HOME", data_home)
                .env("HOME", home)
                .spawn()
                .expect("parallel trash scenario starts"),
        );
    }
    let waits = children.into_iter().map(|mut child| {
        tokio::task::spawn_blocking(move || child.wait().expect("parallel child exits"))
    });
    for (wait, environment) in waits.zip(environments) {
        let status = wait.await.expect("parallel child wait task completes");
        if status.success() {
            std::fs::remove_dir_all(environment).expect("successful trash fixture is removed");
        } else {
            panic!(
                "parallel trash child failed; diagnostics retained at {}",
                environment.display()
            );
        }
    }
}

/// Where recoverable local trash lands in this isolated scenario process.
pub(crate) fn trash_files() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .expect("trash scenarios provide an isolated XDG_DATA_HOME")
        .join("Trash/files")
}

impl Harness {
    async fn new(name: &'static str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let unique = format!(
            "{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let directory = base().join(format!("{name}-{unique}"));
        std::fs::create_dir_all(&directory).unwrap();
        let sim = DriveSim::start();
        let vault = Arc::new(FakeVault::default());
        let engine = Self::open_engine(&directory, &sim, &vault)
            .await
            .expect("Engine opens");
        Self {
            name,
            unique,
            directory,
            sim,
            vault,
            engine,
            accounts: Vec::new(),
            trace: Arc::new(report::Trace::default()),
            recorders: Vec::new(),
            started: Vec::new(),
            passed: false,
        }
    }

    async fn open_engine(
        directory: &std::path::Path,
        sim: &DriveSim,
        vault: &Arc<FakeVault>,
    ) -> EngineResult<Engine> {
        let oauth = directory.join("oauth.json");
        std::fs::write(
            &oauth,
            r#"{"installed":{"client_id":"synthetic-client","redirect_uris":["http://127.0.0.1/"]}}"#,
        )
        .unwrap();
        let client = GoogleDriveClient::with_base_urls(
            format!("{}/drive/v3", sim.base),
            format!("{}/upload/drive/v3", sim.base),
        )
        .unwrap()
        .with_oauth_base(&sim.base)
        .unwrap();
        let mut engine = Engine::open_with_client(
            EngineConfig {
                data_directory: directory.join("accounts"),
                application_id: "test.harness".into(),
                google_oauth_file: Some(oauth),
            },
            Some(client),
        )
        .await?;
        let inner = Arc::get_mut(&mut engine.inner).expect("fresh Engine is uniquely owned");
        use_shared_vault(&mut inner.accounts, vault.clone());
        inner.sources_enabled = true;
        Ok(engine)
    }

    pub fn labels(&self) -> Vec<String> {
        self.accounts.iter().map(|a| a.label.clone()).collect()
    }
    pub fn acct(&self, label: &str) -> &Acct {
        self.accounts
            .iter()
            .find(|a| a.label == label)
            .expect("known account label")
    }
    pub fn local(&self, label: &str) -> Local {
        self.acct(label).local.clone()
    }
    pub fn remote(&self, label: &str) -> Remote {
        self.acct(label).remote.clone()
    }
    pub fn remote_root(&self, label: &str) -> String {
        self.acct(label).remote_root.clone()
    }
    /// Remote identity of the item at `path`, failing the scenario if it does not exist.
    pub fn remote_id(&self, label: &str, path: &str) -> String {
        let acct = self.acct(label);
        acct.remote
            .index(&acct.remote_root)
            .into_iter()
            .find(|(p, _)| p == path)
            .unwrap_or_else(|| self.fail(&format!("no remote item at {path}")))
            .1
    }
    pub fn remote_has(&self, label: &str, path: &str) -> bool {
        let acct = self.acct(label);
        acct.remote
            .index(&acct.remote_root)
            .iter()
            .any(|(p, _)| p == path)
    }
    /// Whether trash retains exactly this content and a receipt for its original local path.
    pub fn in_local_trash(&self, label: &str, source: &str, content: &[u8]) -> bool {
        let files_path = trash_files();
        let info_path = files_path.parent().unwrap().join("info");
        let Ok(files) = std::fs::read_dir(&files_path) else {
            return false;
        };
        let files: Vec<_> = files.filter_map(Result::ok).collect();
        let Ok(infos) = std::fs::read_dir(&info_path) else {
            return false;
        };
        let infos: Vec<_> = infos.filter_map(Result::ok).collect();
        if files.len() != 1 || infos.len() != 1 {
            return false;
        }
        let entry = &files[0];
        let info = match infos[0].file_name().into_string() {
            Ok(name) if name == format!("{}.trashinfo", entry.file_name().to_string_lossy()) => {
                infos[0].path()
            }
            _ => return false,
        };
        let original = self.acct(label).local.path(source);
        let encoded: String = original
            .as_os_str()
            .as_bytes()
            .iter()
            .map(|byte| {
                if byte.is_ascii_alphanumeric() || b"/-_.~".contains(byte) {
                    (*byte as char).to_string()
                } else {
                    format!("%{byte:02X}")
                }
            })
            .collect();
        std::fs::read(entry.path()).is_ok_and(|bytes| bytes == content)
            && std::fs::read_to_string(info).is_ok_and(|receipt| {
                receipt
                    .lines()
                    .any(|line| line == format!("Path={encoded}"))
            })
    }
    pub fn note(&self, what: impl Into<String>) {
        self.trace.action(what.into());
    }

    /// Signs one account in through the real OAuth flow against the simulator and seeds its state.
    pub async fn add_account(&mut self, label: &str, seed: Seed) {
        let subject = format!("{label}-{}", self.unique);
        let remote_root = format!("root-{subject}");
        self.sim.add_account(&subject, &remote_root);
        let remote = self.sim.account(&subject);
        let begin = self
            .engine
            .begin_google_sign_in(BeginGoogleSignInRequest { account_id: None })
            .await
            .unwrap();
        let engine = self.engine.clone();
        let id = begin.connection_id.clone();
        let finish = tokio::spawn(async move {
            engine
                .finish_google_sign_in(FinishGoogleSignInRequest { connection_id: id })
                .await
        });
        callback(&begin, &subject).await;
        let account = finish.await.unwrap().unwrap().account;
        let local = Local::new(self.directory.join(format!("local-{label}")));
        local.mkdir("");
        for dir in &seed.local_dirs {
            local.mkdir(dir);
        }
        for (path, bytes) in &seed.local_files {
            local.write(path, bytes);
        }
        for dir in &seed.remote_dirs {
            ensure_remote_dir(&remote, &remote_root, dir);
        }
        for (path, bytes) in &seed.remote_files {
            let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
            let parent = ensure_remote_dir(&remote, &remote_root, parent);
            remote.create_file(&parent, name, bytes);
        }
        self.trace.action(format!(
            "initial[{label}]: local dirs={:?} files={:?}; remote dirs={:?} files={:?}",
            seed.local_dirs,
            seed.local_files
                .iter()
                .map(|(p, b)| (p.as_str(), b.len()))
                .collect::<Vec<_>>(),
            seed.remote_dirs,
            seed.remote_files
                .iter()
                .map(|(p, b)| (p.as_str(), b.len()))
                .collect::<Vec<_>>(),
        ));
        self.accounts.push(Acct {
            label: label.into(),
            subject,
            account,
            local,
            remote,
            remote_root,
        });
    }

    pub async fn start(&mut self, label: &str, mode: Mode) {
        let request = self.acct(label).request();
        self.trace.action(format!("start[{label}] {mode:?}"));
        let result = match mode {
            Mode::Plain => self.engine.start_synchronization(request).await,
            Mode::InitialAssociation => {
                self.engine
                    .start_synchronization_with_initial_association(request)
                    .await
            }
            Mode::TrashPropagation => {
                self.engine
                    .start_synchronization_with_trash_propagation(request)
                    .await
            }
        };
        result.expect("synchronization starts");
        self.started.retain(|(l, _)| l != label);
        self.started.push((label.into(), mode));
        self.record(label).await;
    }

    pub async fn stop(&self, label: &str) {
        self.trace.action(format!("stop[{label}]"));
        self.engine
            .stop_synchronization(self.acct(label).account.id.clone())
            .await
            .unwrap();
    }

    /// Stops every worker, drops the Engine and opens a new one over the same data, vault and roots.
    pub async fn restart_engine(&mut self) {
        self.trace.action("restart engine (graceful stop)".into());
        for label in self.labels() {
            self.stop(&label).await;
        }
        self.reopen().await;
    }

    /// Drops the Engine without stopping its workers, as a crash would, then reopens it.
    /// Operations in flight keep whatever durable state they had reached.
    pub async fn crash_engine(&mut self) {
        self.trace.action("crash engine (no stop)".into());
        self.reopen().await;
    }

    async fn reopen(&mut self) {
        for handle in self.recorders.drain(..) {
            handle.abort();
        }
        // The data directory admits one Engine; park a scratch one while the old is dropped.
        std::fs::create_dir_all(self.directory.join("scratch")).unwrap();
        let scratch = Self::open_engine(&self.directory.join("scratch"), &self.sim, &self.vault)
            .await
            .expect("scratch Engine opens");
        drop(std::mem::replace(&mut self.engine, scratch));
        let deadline = tokio::time::Instant::now() + TIMEOUT;
        let engine = loop {
            match Self::open_engine(&self.directory, &self.sim, &self.vault).await {
                Ok(engine) => break engine,
                // Dropped workers release their account storage asynchronously.
                Err(error) if error.retryable && tokio::time::Instant::now() < deadline => {
                    tokio::time::sleep(HEARTBEAT).await
                }
                Err(error) => self.fail(&format!("Engine could not be reopened: {error:?}")),
            }
        };
        self.engine = engine;
        for (label, mode) in self.started.clone() {
            self.start_retrying(&label, mode).await;
        }
    }

    /// A dropped Engine releases its writer lease asynchronously; wait until the new one can take it.
    async fn start_retrying(&mut self, label: &str, mode: Mode) {
        let deadline = tokio::time::Instant::now() + TIMEOUT;
        loop {
            let request = self.acct(label).request();
            let result = match mode {
                Mode::Plain => self.engine.start_synchronization(request).await,
                Mode::InitialAssociation => {
                    self.engine
                        .start_synchronization_with_initial_association(request)
                        .await
                }
                Mode::TrashPropagation => {
                    self.engine
                        .start_synchronization_with_trash_propagation(request)
                        .await
                }
            };
            match result {
                Ok(_) => break,
                Err(error)
                    if matches!(
                        error.kind,
                        EngineErrorKind::Synchronization(
                            crate::SynchronizationErrorKind::RootInUse
                        )
                    ) && tokio::time::Instant::now() < deadline =>
                {
                    tokio::time::sleep(HEARTBEAT).await;
                }
                Err(error) => self.fail(&format!("restart could not start {label}: {error:?}")),
            }
        }
        self.trace
            .action(format!("start[{label}] {mode:?} (after reopen)"));
        self.record(label).await;
    }

    /// Starts the Engine's own recorders: public status stream and public activity view.
    async fn record(&mut self, label: &str) {
        let id = self.acct(label).account.id.clone();
        if let Ok(mut status) = self.engine.subscribe_synchronization(id.clone()).await {
            let trace = self.trace.clone();
            let label = label.to_owned();
            self.recorders.push(tokio::spawn(async move {
                trace.status(&label, &status.current());
                while let Some(next) = status.changed().await {
                    trace.status(&label, &next);
                }
            }));
        }
        if let Some(mut view) = self.engine.subscribe_account_synchronization_view(&id) {
            let trace = self.trace.clone();
            let label = label.to_owned();
            self.recorders.push(tokio::spawn(async move {
                trace.view(&label, &view.current());
                while let Some(next) = view.changed().await {
                    trace.view(&label, &next);
                }
            }));
        }
    }

    /// Asks the Engine to collect both sources now, as it does itself after confirmed effects.
    /// Without it, remote-originated changes wait for the provider's 15 s refresh interval.
    pub async fn refresh(&self, label: &str) {
        let id = self.acct(label).account.id.clone();
        let sessions = self.engine.inner.synchronizations.lock().await;
        if let Some(session) = sessions.get(&id) {
            session.orchestrator.request_refresh();
        }
    }

    pub fn view(&self, label: &str) -> Option<Arc<AccountView>> {
        self.engine
            .account_synchronization_view(&self.acct(label).account.id)
    }

    /// Waits until `condition` holds, re-evaluating on provider activity, published status
    /// and a heartbeat for filesystem-only changes. Fails the scenario with a full report on timeout.
    pub async fn wait_until(&self, what: &str, mut condition: impl FnMut(&Self) -> bool) {
        self.try_wait(what, &mut condition)
            .await
            .unwrap_or_else(|why| self.fail(&why));
    }
    pub async fn try_wait(
        &self,
        what: &str,
        condition: &mut dyn FnMut(&Self) -> bool,
    ) -> Result<(), String> {
        let mut provider = self.sim.activity();
        let mut published = self.trace.changes();
        let deadline = tokio::time::Instant::now() + TIMEOUT;
        loop {
            if condition(self) {
                return Ok(());
            }
            tokio::select! {
                _ = provider.changed() => {}
                _ = published.changed() => {}
                _ = tokio::time::sleep(HEARTBEAT) => {}
                _ = tokio::time::sleep_until(deadline) => {
                    return Err(format!("timed out after {TIMEOUT:?} waiting for: {what}"));
                }
            }
        }
    }

    /// True when the real trees agree and the Inventory holds no unfinished operation.
    /// Independent of anything the Engine publishes.
    pub fn data_converged(&self, label: &str) -> bool {
        let acct = self.acct(label);
        acct.local.tree() == acct.remote.tree(&acct.remote_root)
            && self
                .inventory(label)
                .iter()
                .all(|item| invariants::unfinished(item).is_none())
    }

    /// `data_converged`, with an idle worker and a current convergence proof published by the Engine.
    ///
    /// The published proof alone is not trusted: whenever it claims convergence while the
    /// Inventory still records unfinished work, the discrepancy is kept as a finding.
    pub fn converged(&self, label: &str) -> bool {
        let acct = self.acct(label);
        let data = self.data_converged(label);
        let Some(view) = self.engine.account_synchronization_view(&acct.account.id) else {
            return false;
        };
        let Some(root) = &view.root else { return false };
        let published = root.audit.as_ref().is_some_and(|a| {
            a.current
                && a.complete
                && a.coverage_complete
                && a.unconfirmed_operations == 0
                && a.unresolved_conflicts == 0
        }) && root.state.convergence == Convergence::Confirmed
            && root.pending.is_empty();
        let idle = self
            .status(label)
            .is_some_and(|s| s.state == SynchronizationState::Idle);
        if published && !data && acct.local.tree() == acct.remote.tree(&acct.remote_root) {
            let unfinished: Vec<_> = self
                .inventory(label)
                .iter()
                .filter_map(|item| {
                    invariants::unfinished(item)
                        .map(|op| format!("{:?}:{:?} {:?}", op.action, op.state, item.local_path))
                })
                .collect();
            self.trace.finding(format!(
                "[{label}] published Confirmed convergence with equal trees while work was unfinished: operations={unfinished:?}"
            ));
        }
        published && data && idle
    }

    /// Everything that must stop changing for an account to count as at rest.
    fn signature(&self, label: &str) -> String {
        let acct = self.acct(label);
        let revisions: Vec<_> = self
            .inventory(label)
            .iter()
            .map(|i| (i.revision, i.pending_operations.len()))
            .collect();
        let status = self
            .status(label)
            .map(|s| (s.state, s.issue.map(|i| i.kind), s.pending.is_some()));
        format!(
            "{:?}|{:?}|{revisions:?}|{status:?}",
            acct.local.tree(),
            acct.remote.tree(&acct.remote_root)
        )
    }

    /// Waits until the account is at rest, whether converged or deliberately blocked: the worker
    /// is not running and a full monitoring cycle changes neither trees, Inventory nor status.
    pub async fn settle(&self, label: &str) {
        let mut previous = None;
        loop {
            self.observe_cycles(label, 1).await;
            let running = self
                .status(label)
                .is_none_or(|s| s.state == SynchronizationState::Running);
            let now = self.signature(label);
            if !running && previous.as_ref() == Some(&now) {
                return;
            }
            previous = Some(now);
        }
    }

    /// Paths of items whose Inventory records an unresolved conflict.
    pub fn unresolved_conflicts(&self, label: &str) -> Vec<String> {
        let root = self.acct(label).local.root.clone();
        self.inventory(label)
            .iter()
            .filter(|i| i.prior_conflict.as_ref().is_some_and(|c| !c.resolved))
            .map(|i| {
                i.local_path
                    .as_ref()
                    .map(|p| p.strip_prefix(&root).unwrap_or(p).display().to_string())
                    .unwrap_or_default()
            })
            .collect()
    }
    /// A published pending item whose path no longer exists locally and that the Inventory does
    /// not know: nothing can ever resolve it.
    pub fn stale_pending(&self, label: &str) -> Option<String> {
        let path = self.status(label)?.pending?.item.local_path?;
        let known = self
            .inventory(label)
            .iter()
            .any(|i| i.local_path.as_ref() == Some(&path));
        (!self.acct(label).local.exists(&path.to_string_lossy()) && !known)
            .then(|| path.display().to_string())
    }
    /// The blocker category the Engine currently publishes for the account.
    pub fn blocker(&self, label: &str) -> Option<crate::SynchronizationIssueKind> {
        self.status(label).and_then(|s| s.issue.map(|i| i.kind))
    }

    /// Human-readable state of the whole scenario, for diagnosis and exploratory runs.
    pub fn dump(&self) -> String {
        report::render(self, "state dump")
    }

    /// Waits for convergence of one account, then verifies every applicable invariant.
    pub async fn converge(&self, label: &str) {
        self.refresh(label).await;
        let label = label.to_owned();
        self.wait_until(&format!("convergence of account {label}"), |h| {
            h.converged(&label)
        })
        .await;
        self.verify(&label);
    }
    /// Waits until every invariant holds, without requiring the Engine's published proof. For
    /// scenarios whose subject is the data outcome. Inventory facts such as child paths after a
    /// directory rename settle after the trees do, so the invariants are awaited, not sampled.
    pub async fn converge_data(&self, label: &str) {
        self.refresh(label).await;
        let label = label.to_owned();
        self.wait_until(&format!("invariants of account {label} to hold"), |h| {
            h.violations(&label).is_empty()
        })
        .await;
    }
    pub async fn converge_all(&self) {
        for label in self.labels() {
            self.converge(&label).await;
        }
    }

    /// Checks the invariant set and fails with a report if any is violated.
    pub fn verify(&self, label: &str) {
        let violations = self.violations(label);
        if !violations.is_empty() {
            self.fail(&format!("invariants violated for {label}"));
        }
    }
    pub fn violations(&self, label: &str) -> Vec<Violation> {
        invariants::check(self, label)
    }

    /// Reads the account's persisted Inventory without going through the production open path,
    /// which prepares the schema with a write transaction and would contend with the Engine.
    pub fn inventory(&self, label: &str) -> Vec<crate::inventory::models::InventorySnapshot> {
        use sha2::{Digest, Sha256};
        let acct = self.acct(label);
        let scope = synchronization::root_id(&acct.request());
        let file = format!("{:x}.sqlite3", Sha256::digest(acct.account.id.0.as_bytes()));
        let path = self.engine.inner.synchronization_directory.join(file);
        let Ok(connection) = rusqlite::Connection::open_with_flags(
            &path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        ) else {
            return Vec::new();
        };
        connection.busy_timeout(Duration::from_secs(5)).unwrap();
        let mut statement = connection
            .prepare("SELECT snapshot_json FROM inventory_items WHERE account_id = ?1 AND sync_root_id = ?2 ORDER BY record_id")
            .expect("inventory schema");
        statement
            .query_map(rusqlite::params![acct.account.id.0, scope.0], |row| {
                row.get::<_, String>(0)
            })
            .expect("inventory query")
            .map(|json| serde_json::from_str(&json.expect("row")).expect("snapshot decodes"))
            .collect()
    }

    pub fn status(&self, label: &str) -> Option<crate::SynchronizationStatus> {
        let sessions = self.engine.inner.synchronizations.try_lock().ok()?;
        sessions
            .get(&self.acct(label).account.id)
            .map(|s| s.orchestrator.status())
    }

    /// Items the Engine publishes as unresolved for the account.
    pub fn view_pending(&self, label: &str) -> usize {
        self.engine
            .account_synchronization_view(&self.acct(label).account.id)
            .and_then(|v| v.root.as_ref().map(|r| r.pending.len()))
            .unwrap_or(0)
    }
    /// Confirmed Engine actions seen through the public activity view, by kind.
    pub fn completed(&self, label: &str, kind: ActionKind) -> usize {
        self.trace.completed(label, kind, Some(Outcome::Confirmed))
    }
    /// Operations the provider applied on behalf of the Engine.
    pub fn api_mutations(&self, label: &str) -> Vec<drive::Mutation> {
        self.sim.mutations(&self.acct(label).subject)
    }
    /// Provider requests served for the account's endpoint class.
    pub fn requests(&self, label: &str, endpoint: Endpoint) -> usize {
        self.sim.count(&self.acct(label).subject, endpoint)
    }
    /// Requests of this account that were answered with an injected fault.
    pub fn faults_hit(&self, label: &str) -> usize {
        let subject = &self.acct(label).subject;
        self.sim
            .log()
            .iter()
            .filter(|l| l.subject.as_deref() == Some(subject) && l.fault.is_some())
            .count()
    }
    /// Injects a fault into this account's provider traffic only.
    pub fn inject(&self, label: &str, endpoint: Endpoint, fault: Fault, times: Option<usize>) {
        self.trace
            .action(format!("inject[{label}] {endpoint:?} {times:?}"));
        self.sim.inject(
            Some(&self.acct(label).subject),
            Some(endpoint),
            fault,
            times,
        );
    }
    /// Injects a fault into this account's traffic for one remote item only.
    pub fn inject_for(
        &self,
        label: &str,
        endpoint: Endpoint,
        remote_id: &str,
        fault: Fault,
        times: Option<usize>,
    ) {
        self.trace.action(format!(
            "inject[{label}] {endpoint:?} on {remote_id} {times:?}"
        ));
        self.sim.inject_for(
            Some(&self.acct(label).subject),
            Some(endpoint),
            Some(remote_id),
            fault,
            times,
        );
    }
    pub fn clear_faults(&self) {
        self.trace.action("clear faults".into());
        self.sim.clear_faults();
    }
    pub fn set_unavailable(&self, label: &str, unavailable: bool) {
        self.trace
            .action(format!("provider unavailable[{label}]={unavailable}"));
        self.sim
            .set_unavailable(&self.acct(label).subject, unavailable);
    }

    /// Waits for `count` further monitoring cycles of the account. A cycle is observed as a changes
    /// poll served by the provider, or, while the provider refuses service, as a refused request.
    /// Each cycle is requested through the Engine's own refresh path.
    pub async fn observe_cycles(&self, label: &str, count: usize) {
        let progress = |h: &Self| {
            let subject = &h.acct(label).subject;
            h.sim
                .log()
                .iter()
                .filter(|l| {
                    l.subject.as_deref() == Some(subject)
                        && (l.endpoint == Endpoint::Changes || l.status >= 500 || l.fault.is_some())
                })
                .count()
        };
        for _ in 0..count {
            let seen = progress(self);
            self.refresh(label).await;
            self.wait_until("a monitoring cycle", |h| progress(h) > seen)
                .await;
        }
    }

    pub fn fail(&self, why: &str) -> ! {
        panic!("{}", report::render(self, why));
    }

    /// Marks the scenario successful; the report is only produced for failures.
    pub async fn finish(mut self) {
        for label in self.labels() {
            self.stop(&label).await;
        }
        for handle in self.recorders.drain(..) {
            handle.abort();
        }
        self.passed = true;
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        for handle in self.recorders.drain(..) {
            handle.abort();
        }
        if self.passed || !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.directory);
        }
    }
}

fn ensure_remote_dir(remote: &Remote, root: &str, path: &str) -> String {
    let mut parent = root.to_owned();
    for part in path.split('/').filter(|p| !p.is_empty()) {
        parent = remote
            .find(&parent, part)
            .unwrap_or_else(|| remote.create_folder(&parent, part));
    }
    parent
}

async fn callback(begin: &BeginGoogleSignInResult, subject: &str) {
    let url = reqwest::Url::parse(&begin.authorization_url).unwrap();
    let values: HashMap<_, _> = url.query_pairs().into_owned().collect();
    let redirect = reqwest::Url::parse(&values["redirect_uri"]).unwrap();
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", redirect.port().unwrap()))
        .await
        .unwrap();
    let request = format!(
        "GET {}?state={}&code=code-{subject} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        redirect.path(),
        values["state"]
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).await.unwrap();
}

#[allow(dead_code)]
fn _state(_: SynchronizationState, _: &Entry) {}
