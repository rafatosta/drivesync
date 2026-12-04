use super::*;

#[test]
fn private_details_are_absent_by_default_and_removed_immediately() {
    let private = sample_content(false);
    assert!(private.accounts[0].label.is_none());
    assert!(private.accounts[0]
        .featured
        .as_ref()
        .unwrap()
        .file_name
        .is_none());
    assert!(private.featured.as_ref().unwrap().file_name.is_none());

    let shared = sample_content(true);
    assert_eq!(shared.accounts[0].label.as_deref(), Some("Work"));
    assert_eq!(
        shared.featured.as_ref().unwrap().file_name.as_deref(),
        Some("report.pdf")
    );

    let mut store = publisher_impl::SnapshotStore::new(shared);
    assert_eq!(store.current().revision, 1);
    let published = store.replace(private.clone()).unwrap();
    assert_eq!(published.revision, 2);
    assert!(!published.content.details_shared);
    assert!(published.content.accounts[0].label.is_none());
    assert!(published.content.accounts[0]
        .featured
        .as_ref()
        .unwrap()
        .file_name
        .is_none());
    assert!(store.replace(private).is_none());
}

#[test]
fn item_names_are_simple_components_without_paths() {
    let item = SynchronizationItem {
        item_id: None,
        local_path: Some(PathBuf::from("folder/subfolder/report.pdf")),
        display_name: None,
        remote_id: None,
    };
    assert_eq!(
        projection_impl::item_name(&item).as_deref(),
        Some("report.pdf")
    );

    let item = SynchronizationItem {
        item_id: None,
        local_path: None,
        display_name: Some("../../secret.txt".into()),
        remote_id: None,
    };
    assert_eq!(
        projection_impl::item_name(&item).as_deref(),
        Some("secret.txt")
    );
    assert!(projection_impl::simple_name("  ").is_none());
}

#[test]
fn action_and_step_identities_are_stable_and_opaque() {
    let first = projection_impl::action_id([1, 2, 3, 4, 5]);
    assert_eq!(first, projection_impl::action_id([1, 2, 3, 4, 5]));
    assert_ne!(first, projection_impl::action_id([1, 2, 3, 4, 6]));
    assert!(!first.contains("file"));
    assert!(!first.contains('/'));
    assert_eq!(
        projection_impl::step_id([1, 2, 3, 4, 5], 2),
        format!("{first}:2")
    );
    assert_ne!(
        projection_impl::step_id([1, 2, 3, 4, 5], 2),
        projection_impl::step_id([1, 2, 3, 4, 5], 3)
    );
}

#[test]
fn progress_preserves_partial_and_indeterminate_measurements() {
    let partial = Progress {
        coverage: Coverage::Partial,
        primary: Some(Quantity {
            unit: Unit::BytesReceived,
            processed: 10,
            total: None,
        }),
        quantities: Vec::new(),
    };
    let projected = projection_impl::project_progress(&partial, Some(2_048));
    assert_eq!(projected.kind, "partial");
    assert_eq!(projected.unit.as_deref(), Some("bytes-received"));
    assert_eq!(projected.completed, Some(10));
    assert_eq!(projected.total, None);
    assert_eq!(projected.bytes_per_second, Some(2_048));

    let indeterminate = Progress {
        coverage: Coverage::Indeterminate,
        primary: None,
        quantities: Vec::new(),
    };
    let projected = projection_impl::project_progress(&indeterminate, None);
    assert_eq!(projected.kind, "indeterminate");
    assert_eq!(projected.unit, None);
    assert_eq!(projected.completed, None);
    assert_eq!(projected.total, None);
    assert_eq!(projected.bytes_per_second, None);
}

#[test]
fn summary_convergence_and_coverage_names_are_stable() {
    for (value, expected) in [
        (Summary::NotStarted, "unconfigured"),
        (Summary::Starting, "initializing"),
        (Summary::Synchronizing, "syncing"),
        (Summary::Checking, "checking"),
        (Summary::Waiting, "waiting"),
        (Summary::NeedsAttention, "attention"),
        (Summary::Synchronized, "synced"),
        (Summary::Unverified, "unverified"),
        (Summary::Stopping, "stopped"),
        (Summary::Stopped, "stopped"),
        (Summary::Unavailable, "unavailable"),
    ] {
        assert_eq!(projection_impl::summary_key(value), expected);
    }
    for (value, expected) in [
        (Convergence::Unverified, "unverified"),
        (Convergence::Checking, "checking"),
        (Convergence::Confirmed, "confirmed"),
        (Convergence::Stale, "stale"),
        (Convergence::Pending, "pending"),
        (Convergence::CannotConfirm, "cannot-confirm"),
    ] {
        assert_eq!(projection_impl::convergence_key(value), expected);
    }
    for (value, expected) in [
        (Coverage::Unavailable, "unavailable"),
        (Coverage::Indeterminate, "indeterminate"),
        (Coverage::Partial, "partial"),
        (Coverage::Determined, "determined"),
    ] {
        assert_eq!(projection_impl::coverage_key(value), expected);
    }
}

#[test]
fn all_supported_units_have_distinct_external_names() {
    let units = [
        Unit::Bytes,
        Unit::BytesRead,
        Unit::BytesReceived,
        Unit::BytesWritten,
        Unit::BytesSubmitted,
        Unit::BytesSubmittedThisAttempt,
        Unit::BytesConfirmed,
        Unit::BytesHashed,
        Unit::Requests,
        Unit::Pages,
        Unit::Items,
        Unit::Ancestors,
        Unit::RecoveryRecords,
        Unit::Records,
        Unit::Files,
        Unit::Observations,
        Unit::EntriesVisited,
        Unit::EntriesCompleted,
        Unit::Directories,
        Unit::SnapshotItems,
        Unit::ChecksumsReused,
        Unit::ItemsCompared,
        Unit::PagesReceived,
        Unit::PagesRequested,
        Unit::ItemsCollected,
        Unit::DirectoriesPending,
        Unit::Changes,
        Unit::ItemsChecked,
        Unit::Queries,
        Unit::Analyses,
        Unit::PlanOperations,
    ];
    let names: HashSet<_> = units.into_iter().map(projection_impl::unit_key).collect();
    assert_eq!(names.len(), units.len());
    assert!(names.contains("bytes"));
    assert!(names.contains("items"));
    assert!(names.contains("files"));
    assert!(names.contains("directories"));
    assert!(names.contains("pages"));
    assert!(names.contains("records"));
    assert!(names.contains("requests"));
}

#[test]
fn empty_engine_view_is_unconfigured_and_has_no_accounts() {
    let view = empty_view(Summary::NotStarted);
    let content = projection_impl::project(&view, &BTreeMap::new(), false);
    assert_eq!(content.state, "unconfigured");
    assert_eq!(content.health, "needs-attention");
    assert_eq!(content.progress, "unavailable");
    assert!(content.accounts.is_empty());
    assert_eq!(content.active_accounts, 0);
    assert_eq!(content.working_accounts, 0);
    assert_eq!(content.waiting_accounts, 0);
    assert_eq!(content.attention_accounts, 0);
    assert_eq!(content.conflict_count, 0);
    assert!(!content.details_shared);
    assert!(content.featured.is_none());
}

#[test]
fn known_account_without_a_root_is_unconfigured_and_private() {
    let id = AccountId("opaque-account".into());
    let account = AccountView {
        account: id.clone(),
        revision: 1,
        state: state(Summary::NotStarted, Convergence::Unverified),
        root: None,
    };
    let mut view = empty_view(Summary::NotStarted);
    view.accounts.insert(id.clone(), Arc::new(account));
    let mut metadata = BTreeMap::new();
    metadata.insert(
        id,
        AccountMeta {
            provider: "google".into(),
            display_name: Some("Work".into()),
        },
    );

    let private = projection_impl::project(&view, &metadata, false);
    let account = &private.accounts[0];
    assert!(!account.configured);
    assert_eq!(account.health, "needs-attention");
    assert_eq!(account.state, "unconfigured");
    assert_eq!(account.convergence, "unverified");
    assert_eq!(account.provider.as_deref(), Some("google"));
    assert!(account.label.is_none());
    assert!(account.actions.is_empty());
    assert!(account.featured.is_none());

    let shared = projection_impl::project(&view, &metadata, true);
    assert_eq!(shared.accounts[0].label.as_deref(), Some("Work"));
}

#[test]
fn activity_state_names_preserve_outcomes() {
    for (value, expected) in [
        (ActivityState::Running, "running"),
        (
            ActivityState::Waiting(drivesync_engine::sync_view::WaitReason::Provider),
            "waiting",
        ),
        (ActivityState::Finished(Outcome::Completed), "completed"),
        (ActivityState::Finished(Outcome::Confirmed), "confirmed"),
        (ActivityState::Finished(Outcome::Failed), "failed"),
        (ActivityState::Finished(Outcome::Skipped), "skipped"),
        (ActivityState::Finished(Outcome::Interrupted), "interrupted"),
        (ActivityState::Finished(Outcome::Unconfirmed), "unconfirmed"),
        (
            ActivityState::Finished(Outcome::Inconclusive),
            "inconclusive",
        ),
    ] {
        assert_eq!(projection_impl::activity_key(value), expected);
    }
}

#[test]
fn functional_health_keys_are_stable() {
    use crate::services::sync_health::SyncHealth;
    assert_eq!(projection_impl::health_key(SyncHealth::Healthy), "healthy");
    assert_eq!(
        projection_impl::health_key(SyncHealth::Checking),
        "checking"
    );
    assert_eq!(projection_impl::health_key(SyncHealth::Pending), "pending");
    assert_eq!(
        projection_impl::health_key(SyncHealth::NeedsAttention),
        "needs-attention"
    );
}
