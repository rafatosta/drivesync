//! Stateful Drive v3 simulator served over loopback HTTP.
//!
//! The simulator models the remote environment only: identities, metadata, content, parents,
//! a change feed, resumable sessions and strong validators. It never decides what should be
//! synchronized. The real Google client, Observer and Operator talk to it unchanged.
use md5::Md5;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    io::{Read, Write},
    net::{Shutdown, TcpListener, TcpStream},
    sync::{Arc, Condvar, Mutex},
    time::Duration,
};

pub(crate) const FOLDER: &str = "application/vnd.google-apps.folder";
const BINARY: &str = "application/octet-stream";

/// Coarse classification of provider requests, used to target faults and to count work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Endpoint {
    Token,
    UserInfo,
    StartToken,
    Changes,
    List,
    Metadata,
    Download,
    GenerateIds,
    Create,
    Update,
    UploadStart,
    UploadChunk,
    Other,
}

#[derive(Debug, Clone)]
pub(crate) struct Request {
    pub method: String,
    pub path: String,
    pub query: Vec<(String, String)>,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}
impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
    pub fn param(&self, name: &str) -> Option<&str> {
        self.query
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
    fn subject(&self) -> Option<String> {
        self.header("authorization")?
            .strip_prefix("Bearer access-")
            .map(str::to_owned)
    }
    fn segments(&self) -> Vec<&str> {
        self.path.split('/').filter(|s| !s.is_empty()).collect()
    }
    pub fn endpoint(&self) -> Endpoint {
        let s = self.segments();
        let m = self.method.as_str();
        match (s.as_slice(), m) {
            (["token"], _) => Endpoint::Token,
            (["v1", "userinfo"], _) => Endpoint::UserInfo,
            (["upload", _, _, "files", ..], "POST" | "PATCH")
                if self.param("upload_id").is_none() =>
            {
                Endpoint::UploadStart
            }
            (["upload", _, _, "files", id], "PUT")
                if self.param("upload_id").is_none() && !id.is_empty() =>
            {
                Endpoint::UploadStart
            }
            (["upload", ..], "PUT") => Endpoint::UploadChunk,
            (["drive", _, "changes", "startPageToken"], _) => Endpoint::StartToken,
            (["drive", _, "changes"], _) => Endpoint::Changes,
            (["drive", _, "files", "generateIds"], _) => Endpoint::GenerateIds,
            (["drive", _, "files"], "GET") => Endpoint::List,
            (["drive", _, "files"], "POST") => Endpoint::Create,
            (["drive", _, "files", _], "GET") if self.param("alt") == Some("media") => {
                Endpoint::Download
            }
            (["drive", _, "files", _], "GET") => Endpoint::Metadata,
            (["drive", _, "files", _], "PATCH") => Endpoint::Update,
            _ => Endpoint::Other,
        }
    }
    /// Remote item targeted by the request, when it names one.
    pub fn file_id(&self) -> Option<String> {
        let s = self.segments();
        match s.as_slice() {
            ["drive", _, "files", id, ..] if *id != "generateIds" => Some((*id).into()),
            ["upload", _, "files", id] => Some((*id).into()),
            _ => None,
        }
    }
}

/// One observed request and its outcome, retained for diagnostics and redundancy checks.
#[derive(Debug, Clone)]
pub(crate) struct Logged {
    pub seq: u64,
    /// Causal marker assigned when the request entered the simulator.
    pub started_causal: u64,
    /// Provider change-feed revision observed by a successful changes request.
    pub observed_revision: Option<u64>,
    /// Synthetic numeric cursor only; arbitrary provider query values stay redacted.
    pub requested_cursor: Option<u64>,
    pub at_ms: u128,
    pub subject: Option<String>,
    pub endpoint: Endpoint,
    pub method: String,
    pub target: String,
    pub file_id: Option<String>,
    pub status: u16,
    pub fault: Option<&'static str>,
}

struct RequestResult {
    subject: Option<String>,
    endpoint: Endpoint,
    file_id: Option<String>,
    status: u16,
    fault: Option<&'static str>,
    started_causal: u64,
    observed_revision: Option<u64>,
}

/// Blocks a matching request until the test releases it, so the scenario controls interleavings.
#[derive(Default)]
pub(crate) struct Gate {
    state: Mutex<(usize, bool, Option<std::time::Instant>)>,
    open: Condvar,
    arrived: tokio::sync::Notify,
}
impl Gate {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }
    fn pass(&self) {
        let mut state = self.state.lock().unwrap();
        state.0 += 1;
        state.2.get_or_insert_with(std::time::Instant::now);
        self.arrived.notify_one();
        while !state.1 {
            state = self.open.wait(state).unwrap();
        }
    }
    /// Completes once a request is held by the gate.
    pub async fn held(&self) {
        loop {
            if self.state.lock().unwrap().0 > 0 {
                return;
            }
            self.arrived.notified().await;
        }
    }
    pub fn release(&self) {
        self.state.lock().unwrap().1 = true;
        self.open.notify_all();
    }
    pub fn first_arrival(&self) -> Option<std::time::Instant> {
        self.state.lock().unwrap().2
    }
    pub fn arrivals(&self) -> usize {
        self.state.lock().unwrap().0
    }
    pub fn is_released(&self) -> bool {
        self.state.lock().unwrap().1
    }
}

#[derive(Clone)]
pub(crate) enum Fault {
    /// Answers with an error status without touching state.
    Status(u16),
    /// Closes the connection without applying or answering.
    Drop,
    /// Applies the request, then closes the connection: the caller cannot know the effect.
    DropAfterApply,
    /// Sends headers promising the full body, then only this many body bytes.
    Truncate(usize),
    Delay(Duration),
    /// Holds the request before it is applied.
    Hold(Arc<Gate>),
    /// Holds the request after it is applied but before any answer is sent.
    HoldAfterApply(Arc<Gate>),
}
struct Rule {
    subject: Option<String>,
    endpoint: Option<Endpoint>,
    file_id: Option<String>,
    fault: Fault,
    remaining: Option<usize>,
}

struct Node {
    id: String,
    name: String,
    parents: Vec<String>,
    mime: String,
    content: Vec<u8>,
    /// Digests are computed once per content: debug builds hash slowly and tests poll often.
    sha256: String,
    omit_sha256: bool,
    md5: String,
    trashed: bool,
    version: u64,
    content_version: u64,
    modified: u64,
    app_properties: BTreeMap<String, String>,
    properties: BTreeMap<String, String>,
    read_only: bool,
}
impl Node {
    fn folder(&self) -> bool {
        self.mime == FOLDER
    }
}
enum Target {
    Create {
        id: String,
        meta: Value,
    },
    Update {
        id: String,
        if_match: Option<String>,
    },
}
struct Upload {
    target: Target,
    total: Option<u64>,
    buf: Vec<u8>,
    done: Option<String>,
}
struct Drive {
    nodes: BTreeMap<String, Node>,
    seq: u64,
    changes: Vec<(u64, String)>,
    uploads: HashMap<String, Upload>,
    clock: u64,
    next_id: u64,
    /// Effects of the request being handled; committed to `by_api` only for API requests.
    scratch: Vec<Mutation>,
    by_api: Vec<Mutation>,
}
/// Mutations that reached provider state, in order. Used to prove absence of redundant work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Mutation {
    Create { id: String, name: String },
    Content { id: String, size: u64 },
    Rename { id: String, name: String },
    Move { id: String, parent: String },
    Trash { id: String },
}
struct Inner {
    drives: BTreeMap<String, Drive>,
    rules: Vec<Rule>,
    gates: Vec<Arc<Gate>>,
    log: Vec<Logged>,
    diagnostics: Vec<Value>,
    unavailable: Vec<String>,
    base: String,
    next_session: u64,
    causal_seq: u64,
    started: std::time::Instant,
}

/// Handle to the shared simulator. Cloning shares the same remote world.
#[derive(Clone)]
pub(crate) struct DriveSim {
    inner: Arc<Mutex<Inner>>,
    activity: Arc<tokio::sync::watch::Sender<u64>>,
    pub base: String,
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

impl DriveSim {
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("loopback listener");
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (activity, _) = tokio::sync::watch::channel(0);
        let sim = Self {
            inner: Arc::new(Mutex::new(Inner {
                drives: BTreeMap::new(),
                rules: Vec::new(),
                gates: Vec::new(),
                log: Vec::new(),
                diagnostics: Vec::new(),
                unavailable: Vec::new(),
                base: base.clone(),
                next_session: 0,
                causal_seq: 0,
                started: std::time::Instant::now(),
            })),
            activity: Arc::new(activity),
            base,
        };
        let server = sim.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                let server = server.clone();
                std::thread::spawn(move || server.serve(stream));
            }
        });
        sim
    }
    /// Notifies on every handled request; lets tests wait without polling blindly.
    pub fn activity(&self) -> tokio::sync::watch::Receiver<u64> {
        self.activity.subscribe()
    }

    /// Creates the independent remote world of one account, with an empty root folder.
    pub fn add_account(&self, subject: &str, root_id: &str) {
        let mut inner = self.inner.lock().unwrap();
        let mut drive = Drive {
            nodes: BTreeMap::new(),
            seq: 0,
            changes: Vec::new(),
            uploads: HashMap::new(),
            clock: 0,
            next_id: 0,
            scratch: Vec::new(),
            by_api: Vec::new(),
        };
        drive.insert(
            root_id.into(),
            "Remote root".into(),
            vec!["sim-my-drive".into()],
            FOLDER.into(),
            Vec::new(),
        );
        inner.drives.insert(subject.into(), drive);
    }
    pub fn account(&self, subject: &str) -> Remote {
        Remote {
            sim: self.clone(),
            subject: subject.into(),
        }
    }

    pub fn inject(
        &self,
        subject: Option<&str>,
        endpoint: Option<Endpoint>,
        fault: Fault,
        times: Option<usize>,
    ) {
        self.inject_for(subject, endpoint, None, fault, times)
    }
    pub fn inject_for(
        &self,
        subject: Option<&str>,
        endpoint: Option<Endpoint>,
        file_id: Option<&str>,
        fault: Fault,
        times: Option<usize>,
    ) {
        let mut inner = self.inner.lock().unwrap();
        match &fault {
            Fault::Hold(gate) | Fault::HoldAfterApply(gate) => inner.gates.push(gate.clone()),
            _ => {}
        }
        inner.rules.push(Rule {
            subject: subject.map(str::to_owned),
            endpoint,
            file_id: file_id.map(str::to_owned),
            fault,
            remaining: times,
        });
    }
    pub fn clear_faults(&self) {
        let (rules, gates) = {
            let mut inner = self.inner.lock().unwrap();
            (
                std::mem::take(&mut inner.rules),
                std::mem::take(&mut inner.gates),
            )
        };
        drop(rules);
        for gate in gates {
            gate.release();
        }
    }
    /// Makes every API request of the account fail with HTTP 503 until restored.
    pub fn set_unavailable(&self, subject: &str, unavailable: bool) {
        let mut inner = self.inner.lock().unwrap();
        inner.unavailable.retain(|s| s != subject);
        if unavailable {
            inner.unavailable.push(subject.into());
        }
        drop(inner);
        self.activity.send_modify(|n| *n += 1);
    }
    /// Barrier state sampled before failure cleanup releases provider threads.
    pub fn barriers(&self) -> Vec<(usize, bool)> {
        self.inner
            .lock()
            .unwrap()
            .gates
            .iter()
            .map(|gate| (gate.arrivals(), gate.is_released()))
            .collect()
    }
    pub fn elapsed_ms(&self) -> u128 {
        self.inner.lock().unwrap().started.elapsed().as_millis()
    }
    pub fn diagnostics(&self) -> Vec<Value> {
        self.inner.lock().unwrap().diagnostics.clone()
    }
    fn diagnostic(&self, request: u64, phase: &str) {
        let mut inner = self.inner.lock().unwrap();
        inner.causal_seq += 1;
        let marker = inner.causal_seq;
        let at_ms = inner.started.elapsed().as_millis();
        inner
            .diagnostics
            .push(json!({"marker": marker, "request": request, "phase": phase, "at_ms": at_ms}));
    }
    pub fn log(&self) -> Vec<Logged> {
        self.inner.lock().unwrap().log.clone()
    }
    pub fn count(&self, subject: &str, endpoint: Endpoint) -> usize {
        self.inner
            .lock()
            .unwrap()
            .log
            .iter()
            .filter(|l| l.subject.as_deref() == Some(subject) && l.endpoint == endpoint)
            .count()
    }
    pub fn mutations(&self, subject: &str) -> Vec<Mutation> {
        let inner = self.inner.lock().unwrap();
        inner
            .drives
            .get(subject)
            .map(|d| d.by_api.clone())
            .unwrap_or_default()
    }

    fn serve(&self, mut stream: TcpStream) {
        let Some(request) = read_request(&mut stream) else {
            return;
        };
        let endpoint = request.endpoint();
        let subject = request.subject();
        let file_id = request.file_id();
        let (fault, started_causal) = {
            let mut inner = self.inner.lock().unwrap();
            inner.causal_seq += 1;
            let started_causal = inner.causal_seq;
            let subject_ref = subject.as_deref();
            let position = inner.rules.iter().position(|r| {
                r.subject.as_deref().is_none_or(|s| Some(s) == subject_ref)
                    && r.endpoint.is_none_or(|e| e == endpoint)
                    && r.file_id
                        .as_deref()
                        .is_none_or(|f| Some(f) == file_id.as_deref())
            });
            let fault = position.map(|i| {
                let fault = inner.rules[i].fault.clone();
                if let Some(n) = &mut inner.rules[i].remaining {
                    *n -= 1;
                    if *n == 0 {
                        inner.rules.remove(i);
                    }
                }
                fault
            });
            inner.diagnostics.push(json!({"marker": started_causal, "request": started_causal, "phase": "request started", "account": subject, "endpoint": format!("{endpoint:?}"), "method": request.method, "file_id": file_id, "fault": fault.as_ref().map(|f| match f { Fault::Status(_) => "status", Fault::Drop => "drop", Fault::DropAfterApply => "drop-after-apply", Fault::Truncate(_) => "truncate", Fault::Delay(_) => "delay", Fault::Hold(_) => "hold", Fault::HoldAfterApply(_) => "hold-after-apply" })}));
            (fault, started_causal)
        };
        let mut label = None;
        let mut truncate = None;
        let mut after = None;
        let mut reply = None;
        match fault {
            Some(Fault::Status(code)) => {
                label = Some("status");
                reply = Some(Reply::json(
                    code,
                    json!({"error": {"code": code, "message": "injected"}}),
                ));
            }
            Some(Fault::Drop) => {
                self.record(
                    &request,
                    RequestResult {
                        subject,
                        endpoint,
                        file_id,
                        status: 0,
                        fault: Some("drop"),
                        started_causal,
                        observed_revision: None,
                    },
                );
                let _ = stream.shutdown(Shutdown::Both);
                return;
            }
            Some(Fault::DropAfterApply) => after = Some(Fault::DropAfterApply),
            Some(Fault::Truncate(n)) => truncate = Some(n),
            Some(Fault::Delay(d)) => std::thread::sleep(d),
            Some(Fault::Hold(gate)) => gate.pass(),
            Some(Fault::HoldAfterApply(gate)) => after = Some(Fault::HoldAfterApply(gate)),
            None => {}
        }
        let (reply, observed_revision) = if let Some(reply) = reply {
            (reply, None)
        } else {
            self.handle(&request, subject.as_deref(), endpoint, started_causal)
        };
        self.diagnostic(
            started_causal,
            "request processed; consult mutation journal for actual effects",
        );
        match after {
            Some(Fault::DropAfterApply) => {
                self.record(
                    &request,
                    RequestResult {
                        subject,
                        endpoint,
                        file_id,
                        status: 0,
                        fault: Some("drop-after-apply"),
                        started_causal,
                        observed_revision,
                    },
                );
                let _ = stream.shutdown(Shutdown::Both);
                return;
            }
            Some(Fault::HoldAfterApply(gate)) => gate.pass(),
            _ => {}
        }
        self.record(
            &request,
            RequestResult {
                subject,
                endpoint,
                file_id,
                status: reply.status,
                fault: label.or(truncate.map(|_| "truncate")),
                started_causal,
                observed_revision,
            },
        );
        let written = reply.write(&mut stream, truncate);
        self.diagnostic(
            started_causal,
            if written {
                "response written to socket; Engine receipt unproven"
            } else {
                "response socket write failed; delivery unconfirmed"
            },
        );
    }

    fn record(&self, request: &Request, result: RequestResult) {
        let mut inner = self.inner.lock().unwrap();
        inner.causal_seq += 1;
        let seq = inner.log.len() as u64;
        let target = if request.query.is_empty() {
            request.path.clone()
        } else {
            let q: Vec<_> = request
                .query
                .iter()
                .filter(|(k, _)| k != "fields")
                .map(|(k, _)| format!("{k}=<omitted>"))
                .collect();
            format!("{}?{}", request.path, q.join("&"))
        };
        let at_ms = inner.started.elapsed().as_millis();
        inner.log.push(Logged {
            seq,
            started_causal: result.started_causal,
            observed_revision: result.observed_revision,
            requested_cursor: (result.endpoint == Endpoint::Changes)
                .then(|| request.param("pageToken").and_then(|v| v.parse().ok()))
                .flatten(),
            at_ms,
            subject: result.subject,
            endpoint: result.endpoint,
            method: request.method.clone(),
            target,
            file_id: result.file_id,
            status: result.status,
            fault: result.fault,
        });
        drop(inner);
        self.activity.send_modify(|n| *n += 1);
    }

    fn handle(
        &self,
        request: &Request,
        subject: Option<&str>,
        endpoint: Endpoint,
        started_causal: u64,
    ) -> (Reply, Option<u64>) {
        if endpoint == Endpoint::Token {
            return (token(request), None);
        }
        let Some(subject) = subject else {
            return (Reply::error(401), None);
        };
        let mut guard = self.inner.lock().unwrap();
        let inner = &mut *guard;
        if inner.unavailable.iter().any(|s| s == subject) {
            return (Reply::error(503), None);
        }
        if endpoint == Endpoint::UserInfo {
            return (
                Reply::json(
                    200,
                    json!({"sub": subject, "email": format!("{subject}@example.invalid"), "name": subject}),
                ),
                None,
            );
        }
        let base = inner.base.clone();
        let session_id = {
            inner.next_session += 1;
            inner.next_session
        };
        let Some(drive) = inner.drives.get_mut(subject) else {
            return (Reply::error(401), None);
        };
        let observed_revision = (endpoint == Endpoint::Changes).then_some(drive.seq);
        let reply = route(drive, request, endpoint, &base, session_id);
        let applied = std::mem::take(&mut drive.scratch);
        let effects: Vec<_> = applied.iter().map(|effect| format!("{effect:?}")).collect();
        let revision = drive.seq;
        drive.by_api.extend(applied);
        inner.causal_seq += 1;
        let marker = inner.causal_seq;
        inner.diagnostics.push(json!({"marker": marker, "request": started_causal, "phase": "provider effects observed under state lock", "effects": effects, "revision": revision, "observed_feed_revision": observed_revision}));
        (reply, observed_revision)
    }
}

impl Drive {
    fn note(&mut self, m: Mutation) {
        self.scratch.push(m);
    }
    fn tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }
    fn touch(&mut self, id: &str) {
        self.seq += 1;
        let seq = self.seq;
        self.changes.push((seq, id.to_owned()));
    }
    fn insert(
        &mut self,
        id: String,
        name: String,
        parents: Vec<String>,
        mime: String,
        content: Vec<u8>,
    ) {
        let clock = self.tick();
        self.nodes.insert(
            id.clone(),
            Node {
                id: id.clone(),
                name,
                parents,
                mime,
                sha256: sha256_hex(&content),
                omit_sha256: false,
                md5: format!("{:x}", Md5::digest(&content)),
                content,
                trashed: false,
                version: 1,
                content_version: 1,
                modified: clock,
                app_properties: BTreeMap::new(),
                properties: BTreeMap::new(),
                read_only: false,
            },
        );
        self.touch(&id);
    }
    fn effectively_trashed(&self, id: &str) -> bool {
        let mut next = Some(id.to_owned());
        for _ in 0..64 {
            let Some(current) = next else { return false };
            let Some(node) = self.nodes.get(&current) else {
                return false;
            };
            if node.trashed {
                return true;
            }
            next = node.parents.first().cloned();
        }
        false
    }
    fn descendants(&self, id: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut stack = vec![id.to_owned()];
        while let Some(parent) = stack.pop() {
            for node in self.nodes.values().filter(|n| n.parents.contains(&parent)) {
                out.push(node.id.clone());
                stack.push(node.id.clone());
            }
        }
        out
    }
    fn etag(&self, id: &str) -> Option<String> {
        self.nodes
            .get(id)
            .map(|n| format!("\"{}-{}\"", n.id, n.version))
    }
    fn json(&self, id: &str, v2: bool) -> Option<Value> {
        let n = self.nodes.get(id)?;
        let trashed = self.effectively_trashed(id);
        let folder = n.folder();
        let writable = !n.read_only;
        let caps = json!({
            "canEdit": writable, "canRename": writable, "canTrash": writable, "canUntrash": writable,
            "canMoveItemWithinDrive": writable, "canDelete": false, "canDownload": !folder,
            "canAddChildren": folder && writable, "canListChildren": folder,
        });
        let mut v = json!({
            "id": n.id, "mimeType": n.mime, "version": n.version.to_string(),
            "modifiedTime": timestamp(n.modified), "trashed": trashed, "capabilities": caps,
            "ownedByMe": true,
        });
        let o = v.as_object_mut().unwrap();
        if !folder {
            o.insert("size".into(), json!(n.content.len().to_string()));
            o.insert("md5Checksum".into(), json!(n.md5));
            if !n.omit_sha256 {
                o.insert("sha256Checksum".into(), json!(n.sha256));
            }
            o.insert(
                "headRevisionId".into(),
                json!(format!("rev-{}-{}", n.id, n.content_version)),
            );
        }
        if v2 {
            o.insert("title".into(), json!(n.name));
            o.insert(
                "fileSize".into(),
                o.get("size").cloned().unwrap_or(Value::Null),
            );
            o.remove("size");
            o.insert("labels".into(), json!({"trashed": trashed}));
            o.insert(
                "parents".into(),
                Value::Array(n.parents.iter().map(|p| json!({"id": p})).collect()),
            );
            o.insert("etag".into(), json!(self.etag(id)));
            let mut props = Vec::new();
            for (k, val) in &n.app_properties {
                props.push(json!({"key": k, "value": val, "visibility": "PRIVATE"}));
            }
            for (k, val) in &n.properties {
                props.push(json!({"key": k, "value": val, "visibility": "PUBLIC"}));
            }
            o.insert("properties".into(), Value::Array(props));
        } else {
            o.insert("name".into(), json!(n.name));
            o.insert("parents".into(), json!(n.parents));
            o.insert("appProperties".into(), json!(n.app_properties));
            o.insert("properties".into(), json!(n.properties));
        }
        Some(v)
    }
    fn apply_meta(&mut self, id: &str, meta: &Value, v2: bool) {
        let Some(node) = self.nodes.get_mut(id) else {
            return;
        };
        let name_key = if v2 { "title" } else { "name" };
        if let Some(name) = meta.get(name_key).and_then(Value::as_str) {
            node.name = name.into();
        }
        if v2 {
            if let Some(t) = meta.pointer("/labels/trashed").and_then(Value::as_bool) {
                node.trashed = t;
            }
            for p in meta
                .get("properties")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let (Some(k), Some(val)) = (p["key"].as_str(), p["value"].as_str()) else {
                    continue;
                };
                let target = if p["visibility"] == "PUBLIC" {
                    &mut node.properties
                } else {
                    &mut node.app_properties
                };
                target.insert(k.into(), val.into());
            }
        } else {
            if let Some(t) = meta.get("trashed").and_then(Value::as_bool) {
                node.trashed = t;
            }
            for (key, target) in [
                ("appProperties", &mut node.app_properties),
                ("properties", &mut node.properties),
            ] {
                for (k, val) in meta
                    .get(key)
                    .and_then(Value::as_object)
                    .into_iter()
                    .flatten()
                {
                    if let Some(val) = val.as_str() {
                        target.insert(k.clone(), val.into());
                    }
                }
            }
        }
    }
    /// Applies metadata and parent changes, bumping versions and feeding the change log.
    fn update(&mut self, id: &str, meta: &Value, v2: bool, add: &[String], remove: &[String]) {
        let before = self
            .nodes
            .get(id)
            .map(|n| (n.name.clone(), n.trashed, n.parents.clone()));
        self.apply_meta(id, meta, v2);
        let clock = self.tick();
        let Some(node) = self.nodes.get_mut(id) else {
            return;
        };
        node.parents.retain(|p| !remove.contains(p));
        for parent in add {
            if !node.parents.contains(parent) {
                node.parents.push(parent.clone());
            }
        }
        node.version += 1;
        node.modified = clock;
        let after = (node.name.clone(), node.trashed, node.parents.clone());
        let name = node.name.clone();
        if let Some((n, t, p)) = before {
            if n != after.0 {
                self.note(Mutation::Rename {
                    id: id.into(),
                    name,
                });
            }
            if !t && after.1 {
                self.note(Mutation::Trash { id: id.into() });
            }
            if p != after.2 {
                self.note(Mutation::Move {
                    id: id.into(),
                    parent: after.2.first().cloned().unwrap_or_default(),
                });
            }
        }
        self.touch(id);
        if self.nodes.get(id).is_some_and(|n| n.folder()) {
            for child in self.descendants(id) {
                self.touch(&child);
            }
        }
    }
    fn set_content(&mut self, id: &str, bytes: Vec<u8>) {
        let clock = self.tick();
        if let Some(node) = self.nodes.get_mut(id) {
            let size = bytes.len() as u64;
            node.sha256 = sha256_hex(&bytes);
            node.md5 = format!("{:x}", Md5::digest(&bytes));
            node.content = bytes;
            node.version += 1;
            node.content_version += 1;
            node.modified = clock;
            self.note(Mutation::Content {
                id: id.into(),
                size,
            });
            self.touch(id);
        }
    }
    fn fresh_id(&mut self) -> String {
        self.next_id += 1;
        format!("sim-id-{}", self.next_id)
    }
}

fn timestamp(tick: u64) -> String {
    // Monotonic synthetic instants starting at 2026-01-01T00:00:00Z, one second per mutation.
    let secs = 1_767_225_600 + tick;
    let (days, rem) = (secs / 86_400, secs % 86_400);
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.000Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

fn token(request: &Request) -> Reply {
    let form: Vec<(String, String)> = String::from_utf8_lossy(&request.body)
        .split('&')
        .filter_map(|p| p.split_once('='))
        .map(|(k, v)| (decode(k), decode(v)))
        .collect();
    let get = |name: &str| {
        form.iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    };
    let subject = match get("grant_type") {
        Some("refresh_token") => get("refresh_token").and_then(|t| t.strip_prefix("refresh-")),
        _ => get("code").and_then(|c| c.strip_prefix("code-")),
    };
    match subject {
        Some(subject) => Reply::json(
            200,
            json!({"access_token": format!("access-{subject}"), "token_type": "Bearer",
                   "expires_in": 3600, "refresh_token": format!("refresh-{subject}")}),
        ),
        None => Reply::json(400, json!({"error": "invalid_grant"})),
    }
}

fn route(
    drive: &mut Drive,
    request: &Request,
    endpoint: Endpoint,
    base: &str,
    session_id: u64,
) -> Reply {
    let s = request.segments();
    let v2 = s.get(1) == Some(&"v2");
    let list_parents = |name: &str| -> Vec<String> {
        request
            .param(name)
            .map(|v| {
                v.split(',')
                    .filter(|p| !p.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default()
    };
    match endpoint {
        Endpoint::StartToken => {
            Reply::json(200, json!({"startPageToken": (drive.seq + 1).to_string()}))
        }
        Endpoint::GenerateIds => {
            let count: usize = request
                .param("count")
                .and_then(|c| c.parse().ok())
                .unwrap_or(1);
            let ids: Vec<_> = (0..count).map(|_| drive.fresh_id()).collect();
            Reply::json(200, json!({"ids": ids, "space": "drive"}))
        }
        Endpoint::Changes => {
            let Some(from) = request
                .param("pageToken")
                .and_then(|t| t.parse::<u64>().ok())
            else {
                return Reply::error(400);
            };
            let size: usize = request
                .param("pageSize")
                .and_then(|c| c.parse().ok())
                .unwrap_or(100);
            let mut latest: BTreeMap<&str, u64> = BTreeMap::new();
            for (seq, id) in drive.changes.iter().filter(|(seq, _)| *seq >= from) {
                latest.insert(id, *seq);
            }
            let mut ordered: Vec<_> = latest.into_iter().collect();
            ordered.sort_by_key(|(_, seq)| *seq);
            let more = ordered.len() > size;
            ordered.truncate(size);
            let changes: Vec<_> = ordered
                .iter()
                .filter_map(|(id, seq)| {
                    Some(json!({"fileId": id, "removed": false, "changeType": "file",
                                "time": timestamp(*seq), "file": drive.json(id, false)?}))
                })
                .collect();
            let mut body = json!({"changes": changes});
            if more {
                body["nextPageToken"] = json!((ordered.last().unwrap().1 + 1).to_string());
            } else {
                body["newStartPageToken"] = json!((drive.seq + 1).to_string());
            }
            Reply::json(200, body)
        }
        Endpoint::List => list(drive, request),
        Endpoint::Metadata => match s.get(3).and_then(|id| drive.json(id, v2)) {
            Some(v) => {
                let mut reply = Reply::json(200, v);
                reply
                    .headers
                    .push(("ETag".into(), drive.etag(s[3]).unwrap()));
                reply
            }
            None => Reply::error(404),
        },
        Endpoint::Download => download(drive, request, s[3]),
        Endpoint::Create => {
            let Ok(meta) = serde_json::from_slice::<Value>(&request.body) else {
                return Reply::error(400);
            };
            match create(drive, &meta) {
                Ok(id) => Reply::json(200, drive.json(&id, false).unwrap()),
                Err(reply) => reply,
            }
        }
        Endpoint::Update => {
            let id = s[3];
            let Some(node) = drive.nodes.get(id) else {
                return Reply::error(404);
            };
            if let Some(m) = request.header("if-match") {
                if Some(m.to_owned()) != drive.etag(id) {
                    return Reply::error(412);
                }
            }
            let Ok(meta) = serde_json::from_slice::<Value>(&request.body) else {
                return Reply::error(400);
            };
            if node.read_only {
                return Reply::error(403);
            }
            let (add, remove) = (list_parents("addParents"), list_parents("removeParents"));
            if add
                .iter()
                .any(|p| drive.nodes.get(p).is_none_or(|n| !n.folder()))
            {
                return Reply::error(404);
            }
            drive.update(id, &meta, v2, &add, &remove);
            Reply::json(200, drive.json(id, v2).unwrap())
        }
        Endpoint::UploadStart => {
            let Ok(meta) = serde_json::from_slice::<Value>(&request.body) else {
                return Reply::error(400);
            };
            let total = request
                .header("x-upload-content-length")
                .and_then(|v| v.parse().ok());
            let target = if let Some(id) = s.get(4) {
                if !drive.nodes.contains_key(*id) {
                    return Reply::error(404);
                }
                if let Some(m) = request.header("if-match") {
                    if Some(m.to_owned()) != drive.etag(id) {
                        return Reply::error(412);
                    }
                }
                Target::Update {
                    id: (*id).into(),
                    if_match: request.header("if-match").map(str::to_owned),
                }
            } else {
                Target::Create {
                    id: meta
                        .get("id")
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                        .unwrap_or_else(|| drive.fresh_id()),
                    meta: meta.clone(),
                }
            };
            if let Target::Update { id, .. } = &target {
                drive.apply_meta(id, &meta, v2);
            }
            let upload_id = format!("up-{session_id}");
            drive.uploads.insert(
                upload_id.clone(),
                Upload {
                    target,
                    total,
                    buf: Vec::new(),
                    done: None,
                },
            );
            let mut reply = Reply::json(200, json!({}));
            reply.headers.push((
                "Location".into(),
                format!(
                    "{base}{}?upload_id={upload_id}&uploadType=resumable",
                    request.path
                ),
            ));
            reply
        }
        Endpoint::UploadChunk => upload_chunk(drive, request, v2),
        _ => Reply::error(404),
    }
}

fn create(drive: &mut Drive, meta: &Value) -> Result<String, Reply> {
    let id = meta
        .get("id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| drive.fresh_id());
    if drive.nodes.contains_key(&id) {
        return Err(Reply::error(409));
    }
    let parents: Vec<String> = meta
        .get("parents")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|p| p.as_str().map(str::to_owned))
        .collect();
    if parents.iter().any(|p| {
        drive
            .nodes
            .get(p)
            .is_none_or(|n| !n.folder() || n.read_only)
    }) {
        return Err(Reply::error(404));
    }
    let name = meta
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("Untitled")
        .to_owned();
    let mime = meta
        .get("mimeType")
        .and_then(Value::as_str)
        .unwrap_or(BINARY)
        .to_owned();
    drive.insert(id.clone(), name.clone(), parents, mime, Vec::new());
    drive.apply_meta(&id, meta, false);
    drive.note(Mutation::Create {
        id: id.clone(),
        name,
    });
    Ok(id)
}

fn upload_chunk(drive: &mut Drive, request: &Request, v2: bool) -> Reply {
    let Some(upload_id) = request.param("upload_id") else {
        return Reply::error(404);
    };
    let Some(mut upload) = drive.uploads.remove(upload_id) else {
        return Reply::error(404);
    };
    let reply = (|| {
        if let Some(id) = &upload.done {
            return Reply::json(200, drive.json(id, v2).unwrap_or(Value::Null));
        }
        let range = request.header("content-range").unwrap_or("");
        let (spec, total) = range
            .strip_prefix("bytes ")
            .and_then(|r| r.split_once('/'))
            .unwrap_or(("*", "*"));
        if let Ok(t) = total.parse::<u64>() {
            upload.total = Some(t);
        }
        let range_header = |len: usize| {
            let mut reply = Reply::json(308, json!({}));
            reply.body.clear();
            if len > 0 {
                reply
                    .headers
                    .push(("Range".into(), format!("bytes=0-{}", len - 1)));
            }
            reply
        };
        let status_query = spec == "*" && !(total == "0" && request.body.is_empty());
        if status_query {
            return range_header(upload.buf.len());
        }
        if let Some((start, _)) = spec.split_once('-') {
            if start.parse::<usize>().ok() != Some(upload.buf.len()) {
                return range_header(upload.buf.len());
            }
            upload.buf.extend_from_slice(&request.body);
        }
        if upload.total != Some(upload.buf.len() as u64) {
            return range_header(upload.buf.len());
        }
        let bytes = std::mem::take(&mut upload.buf);
        let id = match &upload.target {
            Target::Create { id, meta } => {
                if drive.nodes.contains_key(id) {
                    return Reply::error(409);
                }
                let mut meta = meta.clone();
                meta["id"] = json!(id);
                if let Err(reply) = create(drive, &meta) {
                    return reply;
                }
                drive.set_content(id, bytes);
                id.clone()
            }
            Target::Update { id, if_match } => {
                if if_match
                    .as_ref()
                    .is_some_and(|m| Some(m.clone()) != drive.etag(id))
                {
                    // The session-start metadata already advanced the version only for pure metadata; keep strict.
                    return Reply::error(412);
                }
                drive.set_content(id, bytes);
                id.clone()
            }
        };
        upload.done = Some(id.clone());
        Reply::json(200, drive.json(&id, v2).unwrap())
    })();
    drive.uploads.insert(upload_id.into(), upload);
    reply
}

fn download(drive: &Drive, request: &Request, id: &str) -> Reply {
    let Some(node) = drive.nodes.get(id) else {
        return Reply::error(404);
    };
    if node.folder() {
        return Reply::error(403);
    }
    let mut reply = Reply {
        status: 200,
        headers: vec![("Content-Type".into(), BINARY.into())],
        body: node.content.clone(),
    };
    if let Some(range) = request
        .header("range")
        .and_then(|r| r.strip_prefix("bytes="))
    {
        let (a, b) = range.split_once('-').unwrap_or((range, ""));
        let total = node.content.len();
        let start: usize = a.parse().unwrap_or(0);
        let end = b.parse::<usize>().map_or(total, |e| (e + 1).min(total));
        if start >= end {
            return Reply::error(416);
        }
        reply.status = 206;
        reply.body = node.content[start..end].to_vec();
        reply.headers.push((
            "Content-Range".into(),
            format!("bytes {start}-{}/{total}", end - 1),
        ));
    }
    reply
}

fn list(drive: &Drive, request: &Request) -> Reply {
    let q = request.param("q").unwrap_or("");
    let mut parent = None;
    let mut name = None;
    let mut trashed = None;
    for clause in q.split(" and ") {
        let clause = clause.trim();
        if let Some(rest) = clause.strip_suffix("' in parents") {
            parent = Some(unquote(rest.strip_prefix('\'').unwrap_or(rest)));
        } else if let Some(rest) = clause.strip_prefix("name = '") {
            name = Some(unquote(rest.strip_suffix('\'').unwrap_or(rest)));
        } else if let Some(rest) = clause.strip_prefix("trashed = ") {
            trashed = Some(rest == "true");
        } else {
            return Reply::error(400);
        }
    }
    let mut ids: Vec<_> = drive
        .nodes
        .values()
        .filter(|n| parent.as_ref().is_none_or(|p| n.parents.contains(p)))
        .filter(|n| name.as_ref().is_none_or(|x| &n.name == x))
        .filter(|n| trashed.is_none_or(|t| drive.effectively_trashed(&n.id) == t))
        .map(|n| n.id.clone())
        .collect();
    ids.sort();
    let size: usize = request
        .param("pageSize")
        .and_then(|v| v.parse().ok())
        .unwrap_or(100);
    let from: usize = request
        .param("pageToken")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let page: Vec<_> = ids
        .iter()
        .skip(from)
        .take(size)
        .filter_map(|id| drive.json(id, false))
        .collect();
    let mut body = json!({"files": page, "incompleteSearch": false});
    if from + size < ids.len() {
        body["nextPageToken"] = json!((from + size).to_string());
    }
    Reply::json(200, body)
}
fn unquote(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(n) = chars.next() {
                out.push(n);
            }
        } else {
            out.push(c);
        }
    }
    out
}

struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}
impl Reply {
    fn json(status: u16, body: Value) -> Self {
        Self {
            status,
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: serde_json::to_vec(&body).unwrap(),
        }
    }
    fn error(status: u16) -> Self {
        Self::json(
            status,
            json!({"error": {"code": status, "message": "simulated"}}),
        )
    }
    fn write(self, stream: &mut TcpStream, truncate: Option<usize>) -> bool {
        let mut head = format!(
            "HTTP/1.1 {} X\r\nConnection: close\r\nContent-Length: {}\r\n",
            self.status,
            self.body.len()
        );
        for (k, v) in &self.headers {
            head.push_str(&format!("{k}: {v}\r\n"));
        }
        head.push_str("\r\n");
        let body = truncate.map_or(&self.body[..], |n| &self.body[..n.min(self.body.len())]);
        let written = stream
            .write_all(head.as_bytes())
            .and_then(|()| stream.write_all(body))
            .is_ok();
        let _ = stream.shutdown(Shutdown::Both);
        written
    }
}

fn decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3])
                    .ok()
                    .and_then(|h| u8::from_str_radix(h, 16).ok());
                if let Some(b) = hex {
                    out.push(b);
                    i += 3;
                    continue;
                }
                out.push(b'%');
                i += 1;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn read_request(stream: &mut TcpStream) -> Option<Request> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let head_end = loop {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
    let mut lines = head.lines();
    let mut first = lines.next()?.split(' ');
    let method = first.next()?.to_owned();
    let target = first.next()?.to_owned();
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
        .collect();
    let len = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.parse::<usize>().ok())
        .unwrap_or(0);
    let mut body = buf[head_end..].to_vec();
    while body.len() < len {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    let query = query
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (decode(k), decode(v))
        })
        .collect();
    Some(Request {
        method,
        path: decode(path),
        query,
        headers,
        body,
    })
}

/// Test-side view and manipulation of one account's remote world.
///
/// Mutations made here follow the same state transitions and change feed as API calls,
/// and are not attributed to the Engine in [`DriveSim::mutations`].
#[derive(Clone)]
pub(crate) struct Remote {
    sim: DriveSim,
    pub subject: String,
}
/// One remote item rendered by path, for equality with the local tree.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Entry {
    pub path: String,
    pub directory: bool,
    pub sha256: Option<String>,
    pub size: Option<u64>,
}

impl Remote {
    pub fn revision(&self) -> u64 {
        self.sim
            .inner
            .lock()
            .unwrap()
            .drives
            .get(&self.subject)
            .expect("account exists")
            .seq
    }
    fn with<T>(&self, f: impl FnOnce(&mut Drive) -> T) -> T {
        self.with_marked(f).0
    }
    fn with_marked<T>(&self, f: impl FnOnce(&mut Drive) -> T) -> (T, u64) {
        let mut inner = self.sim.inner.lock().unwrap();
        let (out, changed, revision) = {
            let drive = inner.drives.get_mut(&self.subject).expect("account exists");
            let before = drive.seq;
            let out = f(drive);
            drive.scratch.clear();
            (out, before != drive.seq, drive.seq)
        };
        inner.causal_seq += 1;
        let marker = inner.causal_seq;
        if changed {
            inner.diagnostics.push(json!({"marker": marker, "phase": "remote mutation committed", "account": self.subject, "revision": revision}));
        }
        drop(inner);
        self.sim.activity.send_modify(|n| *n += 1);
        (out, marker)
    }
    pub fn create_folder(&self, parent: &str, name: &str) -> String {
        self.with(|d| {
            let id = d.fresh_id();
            d.insert(
                id.clone(),
                name.into(),
                vec![parent.into()],
                FOLDER.into(),
                Vec::new(),
            );
            id
        })
    }
    pub fn create_native(&self, parent: &str, name: &str, mime: &str) -> String {
        self.with(|d| {
            let id = d.fresh_id();
            d.insert(
                id.clone(),
                name.into(),
                vec![parent.into()],
                mime.into(),
                Vec::new(),
            );
            id
        })
    }
    pub fn mime(&self, id: &str) -> String {
        self.with(|d| d.nodes[id].mime.clone())
    }
    pub fn create_file(&self, parent: &str, name: &str, content: &[u8]) -> String {
        self.create_file_marked(parent, name, content).0
    }
    pub fn create_file_marked(&self, parent: &str, name: &str, content: &[u8]) -> (String, u64) {
        self.with_marked(|d| {
            let id = d.fresh_id();
            d.insert(
                id.clone(),
                name.into(),
                vec![parent.into()],
                BINARY.into(),
                content.to_vec(),
            );
            id
        })
    }
    pub fn modify(&self, id: &str, content: &[u8]) {
        self.with(|d| d.set_content(id, content.to_vec()))
    }
    pub fn modify_marked(&self, id: &str, content: &[u8]) -> u64 {
        self.with_marked(|d| d.set_content(id, content.to_vec())).1
    }
    pub fn rename(&self, id: &str, name: &str) {
        self.with(|d| d.update(id, &json!({"name": name}), false, &[], &[]))
    }
    pub fn rename_marked(&self, id: &str, name: &str) -> u64 {
        self.with_marked(|d| d.update(id, &json!({"name": name}), false, &[], &[]))
            .1
    }
    pub fn move_to(&self, id: &str, parent: &str) {
        self.with(|d| {
            let old = d.nodes[id].parents.clone();
            d.update(id, &json!({}), false, &[parent.into()], &old)
        })
    }
    pub fn move_to_marked(&self, id: &str, parent: &str) -> u64 {
        self.with_marked(|d| {
            let old = d.nodes[id].parents.clone();
            d.update(id, &json!({}), false, &[parent.into()], &old)
        })
        .1
    }
    pub fn trash(&self, id: &str) {
        self.with(|d| d.update(id, &json!({"trashed": true}), false, &[], &[]))
    }
    pub fn trash_marked(&self, id: &str) -> u64 {
        self.with_marked(|d| d.update(id, &json!({"trashed": true}), false, &[], &[]))
            .1
    }
    pub fn set_read_only(&self, id: &str) {
        self.with(|d| {
            d.nodes.get_mut(id).unwrap().read_only = true;
            d.touch(id);
        })
    }
    pub fn read(&self, id: &str) -> Vec<u8> {
        self.with(|d| d.nodes[id].content.clone())
    }
    pub fn exists(&self, id: &str) -> bool {
        self.with(|d| d.nodes.contains_key(id))
    }
    pub fn is_trashed(&self, id: &str) -> bool {
        self.with(|d| d.effectively_trashed(id))
    }
    /// Direct, untrashed children by name, including duplicates.
    pub fn children(&self, parent: &str) -> Vec<(String, String)> {
        self.with(|d| {
            let mut out: Vec<_> = d
                .nodes
                .values()
                .filter(|n| n.parents.iter().any(|p| p == parent) && !d.effectively_trashed(&n.id))
                .map(|n| (n.name.clone(), n.id.clone()))
                .collect();
            out.sort();
            out
        })
    }
    pub fn find(&self, parent: &str, name: &str) -> Option<String> {
        self.children(parent)
            .into_iter()
            .find(|(n, _)| n == name)
            .map(|(_, id)| id)
    }
    pub fn parent(&self, id: &str) -> Option<String> {
        self.with(|d| d.nodes[id].parents.first().cloned())
    }
    /// Every untrashed descendant of the root, rendered by path.
    pub fn tree(&self, root: &str) -> Vec<Entry> {
        self.with(|d| {
            let mut out = Vec::new();
            let mut stack = vec![(root.to_owned(), String::new())];
            while let Some((parent, prefix)) = stack.pop() {
                for n in d
                    .nodes
                    .values()
                    .filter(|n| n.parents.contains(&parent) && !d.effectively_trashed(&n.id))
                {
                    let path = if prefix.is_empty() {
                        n.name.clone()
                    } else {
                        format!("{prefix}/{}", n.name)
                    };
                    out.push(Entry {
                        path: path.clone(),
                        directory: n.folder(),
                        sha256: (!n.folder()).then(|| n.sha256.clone()),
                        size: (!n.folder()).then_some(n.content.len() as u64),
                    });
                    if n.folder() {
                        stack.push((n.id.clone(), path));
                    }
                }
            }
            out.sort();
            out
        })
    }
    /// Path to identity map of every untrashed descendant; duplicate paths keep every identity.
    pub fn index(&self, root: &str) -> Vec<(String, String)> {
        self.with(|d| {
            let mut out = Vec::new();
            let mut stack = vec![(root.to_owned(), String::new())];
            while let Some((parent, prefix)) = stack.pop() {
                for n in d
                    .nodes
                    .values()
                    .filter(|n| n.parents.contains(&parent) && !d.effectively_trashed(&n.id))
                {
                    let path = if prefix.is_empty() {
                        n.name.clone()
                    } else {
                        format!("{prefix}/{}", n.name)
                    };
                    out.push((path.clone(), n.id.clone()));
                    if n.folder() {
                        stack.push((n.id.clone(), path));
                    }
                }
            }
            out.sort();
            out
        })
    }
    /// Trashed items below the root, by id, for loss and permanent-deletion checks.
    pub fn trashed(&self) -> Vec<(String, String)> {
        self.with(|d| {
            d.nodes
                .values()
                .filter(|n| n.trashed)
                .map(|n| (n.id.clone(), n.name.clone()))
                .collect()
        })
    }
}

impl Remote {
    /// Model a valid binary whose metadata exposes MD5 but not a strong content digest.
    pub fn omit_sha256(&self, id: &str) {
        self.with(|drive| drive.nodes.get_mut(id).unwrap().omit_sha256 = true);
    }
}
