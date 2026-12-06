//! Small independent state-machine oracle. Names/content/parents are test values,
//! never values obtained from Analyzer decisions or Inventory baselines.
use super::super::*;

#[derive(Clone, Debug)]
struct Action {
    slot: usize,
    remote: bool,
    kind: u8,
    value: u64,
}
#[derive(Clone, Debug)]
struct Node {
    parent: usize,
    name: String,
    bytes: Vec<u8>,
}
impl Node {
    fn path(&self) -> String {
        format!("p{}/{}", self.parent, self.name)
    }
}
/// Three stable logical slots and two parents bound the model. A missing slot is
/// absence; every live node has a unique name and a present, acyclic parent.
/// Deleted/recreated slots receive a new identity, whereas updates/moves preserve it.
#[derive(Clone, Default)]
struct Tree([Option<Node>; 3]);
impl Tree {
    fn apply(&mut self, a: &Action) {
        let node = &mut self.0[a.slot];
        if a.kind == 4 {
            *node = None;
            return;
        }
        let n = node.get_or_insert_with(|| Node {
            parent: 0,
            name: format!("slot-{}.txt", a.slot),
            bytes: Vec::new(),
        });
        match a.kind {
            0 | 1 | 5 => n.bytes = a.value.to_le_bytes().to_vec(),
            2 => n.name = format!("slot-{}-{}.txt", a.slot, a.value),
            3 => n.parent = 1 - n.parent,
            _ => unreachable!(),
        }
    }
    fn expected(&self) -> Vec<Entry> {
        let mut tree: Vec<_> = (0..2)
            .map(|i| Entry {
                path: format!("p{i}"),
                directory: true,
                sha256: None,
                size: None,
            })
            .collect();
        tree.extend(self.0.iter().flatten().map(|n| Entry {
            path: n.path(),
            directory: false,
            sha256: Some(drive::sha256_hex(&n.bytes)),
            size: Some(n.bytes.len() as u64),
        }));
        tree.sort();
        tree
    }
}
fn actions(mut seed: u64, count: usize) -> Vec<Action> {
    (0..count)
        .map(|_| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            Action {
                slot: (seed >> 32) as usize % 3,
                remote: seed & 1 == 0,
                kind: ((seed >> 40) % 6) as u8,
                value: seed,
            }
        })
        .collect()
}

async fn replay(trace: Vec<Action>, workers: usize) {
    let mut h = Scenario::new("reference-trace")
        .concurrency(workers)
        .account("a", Seed::new().local_dir("p0").local_dir("p1"))
        .launch(Mode::TrashPropagation)
        .await;
    h.converge("a").await;
    let mut baseline = Tree::default();
    for (index, a) in trace.iter().enumerate() {
        h.note(format!("reference step {index}: {a:?}"));
        // Outage/restoration are controlled state changes, not timed sleeps.
        if index % 7 == 3 {
            let request_count = h.sim.log().len();
            h.set_unavailable("a", true);
            h.refresh("a").await;
            h.wait_until("disconnection observed", |h| {
                h.sim
                    .log()
                    .iter()
                    .skip(request_count)
                    .any(|r| r.status == 503)
            })
            .await;
        }
        let mut local = baseline.clone();
        let mut remote = baseline.clone();
        if a.remote {
            remote.apply(a);
        } else {
            local.apply(a);
        }
        let before = baseline.0[a.slot].as_ref();
        let after = if a.remote { &remote } else { &local }.0[a.slot].as_ref();
        let prior_id = before.map(|n| h.remote_id("a", &n.path()));
        if a.remote {
            match (before, after) {
                (None, Some(n)) => {
                    h.remote("a").create_file(
                        &h.remote_id("a", &format!("p{}", n.parent)),
                        &n.name,
                        &n.bytes,
                    );
                }
                (Some(_), None) => h.remote("a").trash(prior_id.as_ref().unwrap()),
                (Some(old), Some(n)) => {
                    let id = prior_id.as_ref().unwrap();
                    if old.name != n.name {
                        h.remote("a").rename(id, &n.name);
                    }
                    if old.parent != n.parent {
                        h.remote("a")
                            .move_to(id, &h.remote_id("a", &format!("p{}", n.parent)));
                    }
                    if old.bytes != n.bytes {
                        h.remote("a").modify(id, &n.bytes);
                    }
                }
                _ => {}
            }
        } else {
            match (before, after) {
                (Some(old), None) => h.local("a").trash(&old.path()),
                (old, Some(n)) => {
                    if let Some(old) = old.filter(|old| old.path() != n.path()) {
                        h.local("a").rename(&old.path(), &n.path());
                    }
                    if a.kind == 5 {
                        h.local("a").write_atomic(&n.path(), &n.bytes);
                    } else if old.is_none_or(|old| old.bytes != n.bytes) {
                        h.local("a").write(&n.path(), &n.bytes);
                    }
                }
                _ => {}
            }
        }
        h.set_unavailable("a", false);
        // Duplicate observation requests must not duplicate effects. The expected
        // state is chosen from the sole writer, independently of plan step order.
        h.refresh("a").await;
        h.refresh("a").await;
        let expected = if a.remote { remote } else { local };
        h.converge("a").await;
        baseline = expected;
        assert_eq!(
            h.local("a").tree(),
            baseline.expected(),
            "step {index} {a:?}: local"
        );
        assert_eq!(
            h.remote("a").tree(&h.remote_root("a")),
            baseline.expected(),
            "step {index} {a:?}: remote"
        );
        if let (Some(id), Some(n)) = (prior_id, baseline.0[a.slot].as_ref()) {
            assert_eq!(h.remote_id("a", &n.path()), id, "step {index}: identity");
        }
        if index % 11 == 10 {
            h.crash_engine().await;
            h.converge("a").await;
        }
    }
    h.finish().await;
}

/// A failing seed is replayed after chunk deletion. Only failures are retained;
/// the result is a smaller reproducible witness, not a claim of global minimality.
#[tokio::test]
async fn seeded_tree_actions_match_independent_reference_suite_extended() {
    super::super::run_isolated_trash_test(
        concat!(
            module_path!(),
            "::seeded_tree_actions_match_independent_reference_suite_extended"
        ),
        tokio::task::LocalSet::new().run_until(campaign()),
    )
    .await;
}
async fn campaign() {
    for workers in [1, 2, 4] {
        for seed in [1, 0xdecafbad] {
            let mut trace = actions(seed, 24);
            if tokio::task::spawn_local(replay(trace.clone(), workers))
                .await
                .is_ok()
            {
                continue;
            }
            let mut attempts = 0;
            let mut chunk = trace.len() / 2;
            while chunk > 0 && attempts < 12 {
                let mut start = 0;
                while start + chunk <= trace.len() && attempts < 12 {
                    attempts += 1;
                    let mut candidate = trace.clone();
                    candidate.drain(start..start + chunk);
                    if tokio::task::spawn_local(replay(candidate.clone(), workers))
                        .await
                        .is_err()
                    {
                        trace = candidate;
                    } else {
                        start += chunk;
                    }
                }
                chunk /= 2;
            }
            panic!("reference counterexample workers={workers} seed={seed}: {trace:?}");
        }
    }
}
