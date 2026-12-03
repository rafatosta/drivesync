//! Failure diagnostics: scenario script, observed activity and final real state.
use super::{invariants, Harness};
use crate::{
    sync_view::{AccountView, ActionKind, ActivityKey, Outcome},
    SynchronizationStatus,
};
use std::{
    collections::{HashSet, VecDeque},
    fmt::Write,
    sync::Mutex,
};

const EVENT_CAP: usize = 400;

/// Observations of the public status and activity streams, in arrival order.
pub(crate) struct Trace {
    inner: Mutex<Inner>,
    changed: tokio::sync::watch::Sender<u64>,
}
#[derive(Default)]
struct Inner {
    start: Option<std::time::Instant>,
    actions: Vec<String>,
    events: VecDeque<String>,
    started: HashSet<ActivityKey>,
    finished: HashSet<ActivityKey>,
    dropped: usize,
    completed: Vec<(String, ActionKind, Outcome, String)>,
    last_status: std::collections::HashMap<String, String>,
    findings: Vec<String>,
}
impl Default for Trace {
    fn default() -> Self {
        Self {
            inner: Mutex::default(),
            changed: tokio::sync::watch::channel(0).0,
        }
    }
}
impl Trace {
    pub fn changes(&self) -> tokio::sync::watch::Receiver<u64> {
        self.changed.subscribe()
    }
    fn bump(&self) {
        self.changed.send_modify(|n| *n += 1);
    }
    /// Engine behavior worth auditing later; kept apart from the activity stream.
    pub fn finding(&self, text: String) {
        let mut inner = self.inner.lock().unwrap();
        if !inner.findings.contains(&text) {
            inner.push_event(format!("FINDING {text}"));
            inner.findings.push(text);
        }
    }
    pub fn findings(&self) -> Vec<String> {
        self.inner.lock().unwrap().findings.clone()
    }
    pub fn action(&self, text: String) {
        let mut inner = self.inner.lock().unwrap();
        inner.push_event(format!("ACTION {text}"));
        inner.actions.push(text);
    }
    pub fn status(&self, label: &str, status: &SynchronizationStatus) {
        let text = format!(
            "{:?}/{:?} item={:?} issue={:?} pending={}",
            status.state,
            status.activity,
            status.current_item.as_ref().and_then(|i| i
                .display_name
                .clone()
                .or(i.local_path.as_ref().map(|p| p.display().to_string()))),
            status.issue.as_ref().map(|i| i.kind),
            status.pending.is_some()
        );
        let mut inner = self.inner.lock().unwrap();
        if inner.last_status.get(label) != Some(&text) {
            inner.last_status.insert(label.into(), text.clone());
            inner.push_event(format!("[{label}] status {text}"));
        }
        drop(inner);
        self.bump();
    }
    pub fn view(&self, label: &str, view: &AccountView) {
        let Some(root) = &view.root else { return };
        let mut inner = self.inner.lock().unwrap();
        for action in &root.actions {
            if inner.started.insert(action.id)
                && !matches!(
                    action.kind,
                    ActionKind::CheckLocal | ActionKind::CheckRemote
                )
            {
                let item = item_name(action.item.as_ref());
                inner.push_event(format!("[{label}] begin {} {item}", action.kind.key()));
            }
        }
        for result in &root.recent {
            if inner.finished.insert(result.id) {
                let item = item_name(result.item.as_ref());
                if !matches!(
                    result.kind,
                    ActionKind::CheckLocal | ActionKind::CheckRemote
                ) {
                    inner.push_event(format!(
                        "[{label}] end {} {item} -> {:?}",
                        result.kind.key(),
                        result.outcome
                    ));
                }
                inner
                    .completed
                    .push((label.into(), result.kind, result.outcome, item));
            }
        }
        drop(inner);
        self.bump();
    }
    pub fn completed(&self, label: &str, kind: ActionKind, outcome: Option<Outcome>) -> usize {
        self.inner
            .lock()
            .unwrap()
            .completed
            .iter()
            .filter(|(l, k, o, _)| l == label && *k == kind && outcome.is_none_or(|x| x == *o))
            .count()
    }
    fn snapshot(&self) -> (Vec<String>, Vec<String>) {
        let inner = self.inner.lock().unwrap();
        (
            inner.actions.clone(),
            std::iter::once(format!(
                "{} earlier observations truncated; order is Harness observation order only",
                inner.dropped
            ))
            .chain(inner.events.iter().cloned())
            .collect(),
        )
    }
}
impl Inner {
    fn push_event(&mut self, text: String) {
        if self.events.len() == EVENT_CAP {
            self.events.pop_front();
            self.dropped += 1;
        }
        let at = self
            .start
            .get_or_insert_with(std::time::Instant::now)
            .elapsed()
            .as_millis();
        self.events.push_back(format!("+{at}ms {text}"));
    }
}
fn item_name(item: Option<&crate::SynchronizationItem>) -> String {
    item.and_then(|i| {
        i.display_name
            .clone()
            .or_else(|| i.local_path.as_ref().map(|p| p.display().to_string()))
    })
    .unwrap_or_default()
}

/// Full failure report. Only built when a scenario fails, so passing runs stay silent.
pub(crate) fn render(h: &Harness, why: &str) -> String {
    let collection_deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let mut out = String::new();
    let (actions, events) = h.trace.snapshot();
    let _ = writeln!(out, "\n==== engine harness failure: {} ====\n{why}", h.name);
    let _ = writeln!(
        out,
        "deadline: limit={:?} elapsed={:?} last_stage={}",
        h.limit,
        h.limit.saturating_sub(h.remaining()),
        h.stage.lock().unwrap()
    );
    let _ = writeln!(out, "scenario start wall-clock estimate={:?}; data generation seed: supplied by individual scenario fixtures, not centrally recorded", std::time::SystemTime::now().checked_sub(h.limit.saturating_sub(h.remaining())));
    let _ = writeln!(
        out,
        "execution={} directory={} remaining={:?} classification={}",
        h.unique,
        h.directory.display(),
        h.remaining(),
        classify(why)
    );
    let _ = writeln!(out, "Evidence is sequential, not atomic. Public subscriptions retain the latest value, not every transition. Expected final state: scenario assertions (no universal expected-tree ledger). No automatic F1–F5 attribution.");
    let _ = writeln!(
        out,
        "provider barriers before release: {:?}",
        h.sim.barriers()
    );
    let _ = writeln!(
        out,
        "global public view (observed now): {:#?}",
        h.engine.synchronization_view()
    );
    let _ = writeln!(out, "\n-- scenario script --");
    for action in &actions {
        let _ = writeln!(out, "  {action}");
    }
    let findings = h.trace.findings();
    if !findings.is_empty() {
        let _ = writeln!(out, "\n-- engine findings --");
        for f in findings {
            let _ = writeln!(out, "  {f}");
        }
    }
    let _ = writeln!(out, "\n-- observed activity (last {EVENT_CAP}) --");
    for event in &events {
        let _ = writeln!(out, "  {event}");
    }
    for acct in &h.accounts {
        if std::time::Instant::now() >= collection_deadline {
            let _ = writeln!(
                out,
                "PARTIAL: diagnostic budget exhausted; remaining accounts not collected"
            );
            break;
        }
        let label = &acct.label;
        let local_before = acct.local.tree();
        let remote_before = acct.remote.tree(&acct.remote_root);
        let inventory_before = h.try_inventory(label);
        let _ = writeln!(
            out,
            "observation start: {:?}; remote revision={}; root={:?}",
            std::time::SystemTime::now(),
            acct.remote.revision(),
            acct.local.root
        );
        let _ = writeln!(out, "\n-- account {label} --");
        let _ = writeln!(
            out,
            "material differences (path, size, full digest): only local={:?}; only remote={:?}",
            local_before
                .iter()
                .filter(|entry| !remote_before.contains(entry))
                .collect::<Vec<_>>(),
            remote_before
                .iter()
                .filter(|entry| !local_before.contains(entry))
                .collect::<Vec<_>>()
        );
        let _ = writeln!(
            out,
            "remote identity index: {:?}",
            acct.remote.index(&acct.remote_root)
        );
        let _ = writeln!(out, "local tree:");
        for e in &local_before {
            let _ = writeln!(
                out,
                "  {} dir={} size={:?} sha={}",
                e.path,
                e.directory,
                e.size,
                e.sha256.clone().unwrap_or_default()
            );
        }
        let _ = writeln!(out, "remote tree:");
        for e in &remote_before {
            let _ = writeln!(
                out,
                "  {} dir={} size={:?} sha={}",
                e.path,
                e.directory,
                e.size,
                e.sha256.clone().unwrap_or_default()
            );
        }
        let _ = writeln!(
            out,
            "engine-private local entries: {:?}",
            acct.local.private_entries()
        );
        let _ = writeln!(out, "published status: {:?}", h.status(label));
        if let Some(view) = h.engine.account_synchronization_view(&acct.account.id) {
            let _ = writeln!(
                out,
                "account public snapshot (separate observation): {view:#?}"
            );
            if let Some(root) = &view.root {
                let _ = writeln!(
                    out,
                    "published view: {:?} audit={:?} pending={}",
                    root.state,
                    root.audit,
                    root.pending.len()
                );
            }
        }
        let _ = writeln!(out, "inventory:");
        let inventory = inventory_before.clone();
        if let Err(error) = &inventory {
            let _ = writeln!(out, "COLLECTION ERROR: {error}");
        }
        for item in inventory.unwrap_or_default() {
            let _ = writeln!(out, "snapshot (historical and unresolved operations retain their own states): {item:#?}");
            let ops: Vec<_> = item
                .pending_operations
                .iter()
                .map(|o| {
                    format!(
                        "{:?}:{:?}@c{}u{}",
                        o.action,
                        o.state,
                        o.created_at.unix_millis % 100_000,
                        o.updated_at.unix_millis % 100_000
                    )
                })
                .collect();
            let _ = writeln!(
                out,
                "  remote={:?} local={:?} baseline={:?} conflict={} ops={ops:?}",
                item.identity.remote_id.as_ref().map(|r| &r.0),
                item.local_path,
                item.baseline.state,
                item.prior_conflict.as_ref().is_some_and(|c| !c.resolved),
            );
        }
        let _ = writeln!(
            out,
            "provider mutations by the Engine: {:?}",
            h.api_mutations(label)
        );
        let local_after = acct.local.tree();
        let remote_after = acct.remote.tree(&acct.remote_root);
        let inventory_after = h.try_inventory(label);
        let changed = local_before != local_after
            || remote_before != remote_after
            || inventory_before != inventory_after;
        let _ = writeln!(out, "temporal evidence: {}. First observation retained; one bounded re-read only. Changes: local={} remote={} inventory={}. Conclusions from mixed sources are inconclusive; previous violations remain recorded. Second material sample: local={local_after:?} remote={remote_after:?}; end={:?}", if changed { "concurrent change detected" } else { "stable across boundary samples (not atomic)" }, local_before != local_after, remote_before != remote_after, inventory_before != inventory_after, std::time::SystemTime::now());
        let violations = if h.try_inventory(label).is_ok() {
            invariants::check(h, label)
        } else {
            Vec::new()
        };
        let _ = writeln!(out, "invariant violations: {}", violations.len());
        for v in violations {
            let _ = writeln!(out, "  VIOLATION {v}");
        }
    }
    let _ = writeln!(
        out,
        "\n-- provider request log (last 60; complete structured log in timeline.json) --"
    );
    let log = h.sim.log();
    for l in log.iter().skip(log.len().saturating_sub(60)) {
        let _ = writeln!(
            out,
            "  #{} +{}ms {:?} {} {} [{}] -> {} {}",
            l.seq,
            l.at_ms,
            l.subject,
            l.method,
            l.target,
            l.file_id.as_deref().unwrap_or("-"),
            l.status,
            l.fault.unwrap_or("")
        );
    }
    let _ = writeln!(out, "Detailed request phases and causal markers: timeline.json. Recorded responses do not prove Engine receipt.");
    out
}

/// Preliminary classification describes evidence, never inferred Engine ownership.
fn classify(why: &str) -> &'static str {
    if why.contains("invariants violated") {
        "invariant violation"
    } else if why.contains("timeout") || why.contains("deadline") {
        "timeout"
    } else if why.contains("Inventory read failed") {
        "Inventory collection failure"
    } else {
        "undetermined cause"
    }
}

/// Synchronous, best-effort fallback also runs during unwinding; it cannot replace the original panic.
pub(crate) fn persist(h: &Harness, why: &str) -> bool {
    if h.reported.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return false;
    }
    let directory = h.directory.join("diagnostics");
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        std::fs::create_dir_all(&directory)?;
        // Persist the original failure before collecting fallible evidence.
        std::fs::write(
            directory.join("report.txt"),
            format!(
                "scenario={} execution={}\nOriginal failure: {why}\nCollection incomplete\n",
                h.name, h.unique
            ),
        )?;
        let (actions, observations) = h.trace.snapshot();
        let timeline = serde_json::json!({"execution": h.unique, "scenario_actions": actions, "harness_observations": observations, "provider_causal_events": h.sim.diagnostics(), "provider_requests": h.sim.log().iter().map(|r| serde_json::json!({"seq": r.seq, "started_causal": r.started_causal, "observed_revision": r.observed_revision, "observed_at_ms": r.at_ms, "account": r.subject, "endpoint": format!("{:?}", r.endpoint), "method": r.method, "target": r.target, "file_id": r.file_id, "status": r.status, "fault": r.fault})).collect::<Vec<_>>(), "ordering": "provider markers are ordered in provider domain only; Harness entries are observation order, not a cross-source causal order"});
        std::fs::write(
            directory.join("timeline.json"),
            serde_json::to_vec_pretty(&timeline)?,
        )?;
        let report = render(h, why);
        std::fs::write(directory.join("report.pending"), report)?;
        std::fs::rename(
            directory.join("report.pending"),
            directory.join("report.txt"),
        )?;
        Ok::<(), std::io::Error>(())
    }));
    let complete = matches!(result, Ok(Ok(())));
    eprintln!(
        "Harness {}: failure details in {}; collection={}",
        h.name,
        directory.display(),
        if complete {
            "complete"
        } else {
            "partial or failed; original failure preserved"
        }
    );
    complete
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connection::harness::{Scenario, Seed};

    #[test]
    fn classification_does_not_infer_known_engine_defects_suite_regular() {
        assert_eq!(classify("F1-like symptom"), "undetermined cause");
        assert_eq!(classify("invariants violated for a"), "invariant violation");
        assert_eq!(classify("individual condition timeout"), "timeout");
    }

    #[tokio::test]
    async fn direct_assertion_preserves_artifacts_and_original_panic_suite_regular() {
        let h = Scenario::new("diagnostic-assertion").prepare().await;
        let path = h.directory.clone();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _h = h;
            assert_eq!(1, 2, "controlled assertion");
        }));
        assert!(result.is_err());
        let report = std::fs::read_to_string(path.join("diagnostics/report.txt")).unwrap();
        assert!(report.contains("original panic remains authoritative"));
        assert!(report.contains("global public view"));
        std::fs::remove_dir_all(path).unwrap();
    }

    #[tokio::test]
    async fn parallel_reports_are_isolated_and_success_is_cleaned_suite_regular() {
        let (a, b) = tokio::join!(
            Scenario::new("diagnostic-parallel").prepare(),
            Scenario::new("diagnostic-parallel").prepare()
        );
        assert_ne!(a.directory, b.directory);
        std::thread::scope(|scope| {
            scope.spawn(|| persist(&a, "controlled timeout"));
            scope.spawn(|| persist(&b, "invariants violated: controlled fixture"));
        });
        let ar = std::fs::read_to_string(a.directory.join("diagnostics/report.txt")).unwrap();
        let br = std::fs::read_to_string(b.directory.join("diagnostics/report.txt")).unwrap();
        assert!(ar.contains("classification=timeout"));
        assert!(br.contains("classification=invariant violation"));
        for report in [&ar, &br] {
            assert!(!report.contains("Authorization:"));
            assert!(!report.contains("access_token"));
            assert!(!report.contains("refresh_token"));
        }
        let paths = [a.directory.clone(), b.directory.clone()];
        a.finish().await;
        b.finish().await;
        assert!(paths.iter().all(|p| !p.exists()));
    }

    #[tokio::test]
    async fn collection_failure_preserves_original_reason_suite_regular() {
        let h = Scenario::new("diagnostic-write-failure").prepare().await;
        std::fs::write(h.directory.join("diagnostics"), b"blocks directory").unwrap();
        assert!(!persist(&h, "original failure"));
        let original = "original failure evidence ".repeat(40);
        let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| h.fail(&original)))
            .unwrap_err();
        assert!(panic.downcast_ref::<String>().unwrap().contains(&original));
        assert!(h.reported.load(std::sync::atomic::Ordering::Relaxed));
        h.finish().await;
    }

    #[tokio::test]
    async fn active_barrier_is_recorded_before_cleanup_suite_regular() {
        let h = Scenario::new("diagnostic-barrier")
            .account("a", Seed::new())
            .prepare()
            .await;
        let gate = crate::connection::harness::Gate::new();
        h.inject(
            "a",
            crate::connection::harness::Endpoint::Changes,
            crate::connection::harness::Fault::Hold(gate.clone()),
            Some(1),
        );
        persist(&h, "controlled provider barrier");
        let report = std::fs::read_to_string(h.directory.join("diagnostics/report.txt")).unwrap();
        assert!(report.contains("[(0, false)]"));
        assert!(!gate.is_released());
        h.clear_faults();
        h.finish().await;
    }
    #[tokio::test]
    async fn invariant_report_contains_real_material_difference_suite_regular() {
        let h = Scenario::new("diagnostic-invariant")
            .account("a", Seed::new())
            .launch(crate::connection::harness::Mode::Plain)
            .await;
        h.converge("a").await;
        // Keep the deliberately divergent fixture stable across the report's independent reads.
        h.stop("a").await;
        h.local("a").write("missing.txt", b"expected");
        let violations = h.violations("a");
        assert!(violations.iter().any(|v| v.invariant == "tree-equality"));
        persist(&h, &format!("invariants violated: {violations:?}"));
        let report = std::fs::read_to_string(h.directory.join("diagnostics/report.txt")).unwrap();
        assert!(report.contains("missing.txt"));
        assert!(report.contains("VIOLATION tree-equality"));
        h.finish().await;
    }

    #[tokio::test]
    async fn applied_unconfirmed_effect_and_fault_are_reported_suite_regular() {
        use crate::connection::harness::{Endpoint, Fault, Mode};
        let mut h = Scenario::new("diagnostic-unconfirmed")
            .account("a", Seed::new().local_file("upload.txt", b"payload"))
            .prepare()
            .await;
        let gate = crate::connection::harness::Gate::new();
        h.inject(
            "a",
            Endpoint::UploadChunk,
            Fault::HoldAfterApply(gate.clone()),
            Some(1),
        );
        h.start("a", Mode::Plain).await;
        h.wait_until("provider applied effect barrier", |_| gate.arrivals() > 0)
            .await;
        assert_eq!(
            h.remote("a").read(&h.remote_id("a", "upload.txt")),
            b"payload"
        );
        assert!(h
            .inventory("a")
            .iter()
            .any(|item| invariants::unfinished(item).is_some()));
        let report = render(&h, "controlled observation of unconfirmed effect");
        assert!(report.contains("[(1, false)]"));
        assert!(report.contains("Running") || report.contains("AppliedUnconfirmed"));
        assert!(report.contains("provider mutations"));
        let events = h.sim.diagnostics();
        assert!(events.iter().any(|e| e["fault"] == "hold-after-apply"));
        assert!(events.iter().any(
            |e| e["phase"] == "request processed; consult mutation journal for actual effects"
        ));
        gate.release();
        h.converge("a").await;
        h.finish().await;
    }
    #[tokio::test]
    async fn expired_condition_produces_timeout_evidence_suite_regular() {
        let h = Scenario::new("diagnostic-timeout").prepare().await;
        tokio::time::pause();
        tokio::time::advance(
            h.remaining()
                .saturating_sub(std::time::Duration::from_millis(80)),
        )
        .await;
        let error = h
            .try_wait("controlled impossible condition", &mut |_| false)
            .await
            .unwrap_err();
        let path = h.directory.clone();
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| h.fail(&error))).is_err());
        drop(h);
        let report = std::fs::read_to_string(path.join("diagnostics/report.txt")).unwrap();
        assert!(report.contains("classification=timeout"));
        assert!(report.contains("controlled impossible condition"));
        std::fs::remove_dir_all(path).unwrap();
    }
    #[tokio::test]
    async fn provider_headers_payloads_and_query_values_are_not_artifacts_suite_regular() {
        let h = Scenario::new("diagnostic-secrets")
            .account("a", Seed::new())
            .prepare()
            .await;
        let sentinel = "diagnostic-secret-must-not-appear";
        let _response = reqwest::Client::new()
            .get(format!(
                "{}/drive/v3/files?access_token={sentinel}",
                h.sim.base
            ))
            .header(
                "Authorization",
                format!("Bearer access-{}", h.acct("a").subject),
            )
            .send()
            .await
            .unwrap();
        persist(&h, "controlled credential exclusion");
        for file in ["report.txt", "timeline.json"] {
            let text = std::fs::read_to_string(h.directory.join("diagnostics").join(file)).unwrap();
            assert!(!text.contains(sentinel));
            assert!(!text.contains(&format!("access-{}", h.acct("a").subject)));
            assert!(!text.contains(&format!("refresh-{}", h.acct("a").subject)));
        }
        h.finish().await;
    }

    #[tokio::test]
    async fn supervisor_partial_report_exists_without_a_child_engine_suite_regular() {
        let h = Scenario::new("diagnostic-supervisor").prepare().await;
        crate::connection::harness::child_diagnostic(
            &h.directory,
            "child-fixture",
            "child spawn failed: controlled fixture",
        );
        let text = std::fs::read_to_string(h.directory.join("diagnostics/report.txt")).unwrap();
        assert!(text.contains("child spawn failed"));
        assert!(text.contains("Partial report"));
        h.finish().await;
    }
    #[tokio::test]
    async fn remote_read_observations_are_not_reported_as_mutations_suite_regular() {
        let h = Scenario::new("diagnostic-remote-read")
            .account("a", Seed::new().remote_file("base.txt", b"base"))
            .prepare()
            .await;
        let before = h.sim.diagnostics();
        let _ = h.remote("a").tree(&h.remote_root("a"));
        let _ = h.remote("a").index(&h.remote_root("a"));
        assert_eq!(h.sim.diagnostics(), before);
        h.remote("a")
            .create_file(&h.remote_root("a"), "new.txt", b"new");
        assert_eq!(h.sim.diagnostics().len(), before.len() + 1);
        h.finish().await;
    }
}
