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
    pub fn total_completed(&self, label: &str) -> usize {
        self.inner
            .lock()
            .unwrap()
            .completed
            .iter()
            .filter(|(l, k, o, _)| {
                l == label
                    && *o == Outcome::Confirmed
                    && !matches!(
                        k,
                        ActionKind::CheckLocal
                            | ActionKind::CheckRemote
                            | ActionKind::Analyze
                            | ActionKind::Verify
                            | ActionKind::ReadInformation
                            | ActionKind::Prepare
                    )
            })
            .count()
    }
    fn snapshot(&self) -> (Vec<String>, Vec<String>) {
        let inner = self.inner.lock().unwrap();
        (
            inner.actions.clone(),
            inner.events.iter().cloned().collect(),
        )
    }
}
impl Inner {
    fn push_event(&mut self, text: String) {
        if self.events.len() == EVENT_CAP {
            self.events.pop_front();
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
    let mut out = String::new();
    let (actions, events) = h.trace.snapshot();
    let _ = writeln!(out, "\n==== engine harness failure: {} ====\n{why}", h.name);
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
        let label = &acct.label;
        let _ = writeln!(out, "\n-- account {label} --");
        let _ = writeln!(out, "local tree:");
        for e in acct.local.tree() {
            let _ = writeln!(
                out,
                "  {} dir={} size={:?} sha={:.8}",
                e.path,
                e.directory,
                e.size,
                e.sha256.clone().unwrap_or_default()
            );
        }
        let _ = writeln!(out, "remote tree:");
        for e in acct.remote.tree(&acct.remote_root) {
            let _ = writeln!(
                out,
                "  {} dir={} size={:?} sha={:.8}",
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
        for item in h.inventory(label) {
            let ops: Vec<_> = item
                .pending_operations
                .iter()
                .map(|o| format!("{:?}:{:?}", o.action, o.state))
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
        let violations = invariants::check(h, label);
        let _ = writeln!(out, "invariant violations: {}", violations.len());
        for v in violations {
            let _ = writeln!(out, "  VIOLATION {v}");
        }
    }
    let _ = writeln!(out, "\n-- provider request log (last 60) --");
    let log = h.sim.log();
    for l in log.iter().skip(log.len().saturating_sub(60)) {
        let _ = writeln!(
            out,
            "  #{} +{}ms {:?} {} {} -> {} {}",
            l.seq,
            l.at_ms,
            l.subject,
            l.method,
            l.target,
            l.status,
            l.fault.unwrap_or("")
        );
    }
    out
}
