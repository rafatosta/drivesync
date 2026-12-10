use super::*;
use crate::detectors::observation::scanner::tests::Sandbox;
fn kind(observation: &Observation) -> ObservationKind {
    match observation {
        Observation::Local { data, .. } => data.event.as_ref().unwrap().kind,
        _ => unreachable!(),
    }
}

#[test]
fn completed_scan_counts_remain_available_after_traversal_children_retire() {
    use crate::detectors::activity as telemetry;
    let s = Sandbox::new();
    std::fs::write(s.0.join("file"), b"content").unwrap();
    let mut observer = LocalObserver::new(
        Scanner::open(
            s.0.clone(),
            SyncRootId("scope".into()),
            &crate::ProviderId("google".into()),
        )
        .unwrap(),
    );
    let channel = telemetry::ActivityChannel::with_diagnostics(
        telemetry::Scope {
            account: crate::AccountId("account".into()),
            root: SyncRootId("scope".into()),
        },
        false,
    );
    let session = channel.open(telemetry::Source::Local);
    let root = session.publisher().begin(
        telemetry::Origin::Local,
        None,
        telemetry::Phase::Prepare,
        telemetry::State::Running,
        telemetry::Details::default(),
    );
    let observing = root.child(
        telemetry::Phase::Observe,
        telemetry::State::Running,
        telemetry::Details::default(),
    );
    observer
        .poll(&CancellationToken::new(), Some(&observing))
        .unwrap();
    let progress = observer.progress();
    observing.finish(telemetry::State::Complete);
    root.transition(telemetry::State::Running, || progress);
    let _idle = root.child(
        telemetry::Phase::Idle,
        telemetry::State::Waiting(telemetry::Wait::Refresh),
        telemetry::Details::default(),
    );
    let snapshot = channel.inbox().snapshot();
    assert!(snapshot
        .current
        .iter()
        .all(|a| a.phase != telemetry::Phase::Traverse));
    let retained = snapshot
        .current
        .iter()
        .find(|a| a.id == root.reference().unwrap().id)
        .unwrap();
    assert_eq!(
        retained
            .details
            .progress
            .iter()
            .flatten()
            .find(|p| p.unit == telemetry::Unit::EntriesVisited)
            .unwrap()
            .completed,
        1
    );
}
#[test]
fn initial_snapshot_and_continuous_edits_removals_and_renames_are_facts_only() {
    let s = Sandbox::new();
    std::fs::write(s.0.join("file"), b"original").unwrap();
    let mut observer = LocalObserver::new(
        Scanner::open(
            s.0.clone(),
            SyncRootId("scope".into()),
            &crate::ProviderId("google".into()),
        )
        .unwrap(),
    );
    let token = CancellationToken::new();
    let (first, _) = observer.poll(&token, None).unwrap();
    assert_eq!(kind(&first[0]), ObservationKind::Snapshot);
    assert!(observer.poll(&token, None).unwrap().0.is_empty());
    std::fs::write(s.0.join("file"), b"changed").unwrap();
    assert_eq!(
        kind(&observer.poll(&token, None).unwrap().0[0]),
        ObservationKind::Modified
    );
    std::fs::rename(s.0.join("file"), s.0.join("renamed")).unwrap();
    let (changes, coverage) = observer.poll(&token, None).unwrap();
    assert_eq!(coverage, ObservationCoverage::Complete);
    assert_eq!(changes.len(), 2);
    assert!(changes.iter().any(|o| kind(o) == ObservationKind::Removed));
    assert!(changes.iter().any(|o| kind(o) == ObservationKind::Created));
}
#[test]
fn failed_round_keeps_previous_snapshot_and_recovery_republishes_evidence() {
    let s = Sandbox::new();
    std::fs::write(s.0.join("file"), b"original").unwrap();
    let mut observer = LocalObserver::new(
        Scanner::open(
            s.0.clone(),
            SyncRootId("scope".into()),
            &crate::ProviderId("google".into()),
        )
        .unwrap(),
    );
    let token = CancellationToken::new();
    observer.poll(&token, None).unwrap();
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    assert!(observer.poll(&cancelled, None).is_err());
    assert_eq!(observer.unavailable(None).len(), 1);
    let (again, _) = observer.poll(&token, None).unwrap();
    assert_eq!(kind(&again[0]), ObservationKind::RecheckRequired);
}
#[test]
fn absence_is_emitted_only_after_a_complete_recovery_round() {
    let s = Sandbox::new();
    std::fs::write(s.0.join("file"), b"original").unwrap();
    let mut observer = LocalObserver::new(
        Scanner::open(
            s.0.clone(),
            SyncRootId("scope".into()),
            &crate::ProviderId("google".into()),
        )
        .unwrap(),
    );
    let token = CancellationToken::new();
    observer.poll(&token, None).unwrap();
    let failed = CancellationToken::new();
    failed.cancel();
    assert!(observer.poll(&failed, None).is_err());
    std::fs::remove_file(s.0.join("file")).unwrap();
    assert!(observer.unavailable(None).iter().all(|observation|matches!(observation,Observation::Local {data,..} if data.state==FileState::Unavailable)));
    let (recovered, coverage) = observer.poll(&token, None).unwrap();
    assert_eq!(coverage, ObservationCoverage::Complete);
    assert_eq!(recovered.len(), 1);
    assert_eq!(kind(&recovered[0]), ObservationKind::Removed);
}
