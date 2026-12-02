use super::*;
#[test]
fn waiting_idle_and_uncertain_status_do_not_claim_synchronization() {
    let mut status = SynchronizationStatus {
        work: Default::default(),
        pending: None,
        account_id: drivesync_engine::AccountId("account".into()),
        state: SynchronizationState::Waiting,
        activity: SynchronizationActivity::Observing,
        current_item: None,
        current_operation: None,
        progress: None,
        verification: None,
        issue: None,
        updated_at: drivesync_engine::Timestamp { unix_millis: 0 },
    };
    assert_eq!(
        description(&status),
        gettext("Waiting for the computer and Drive scans to finish.")
    );
    status.state = SynchronizationState::Idle;
    assert_eq!(description(&status), gettext("No pending operations."));
    status.issue = Some(drivesync_engine::SynchronizationIssue {
        kind: SynchronizationIssueKind::RecoveryRequired,
        retryable: false,
    });
    assert_eq!(
        description(&status),
        gettext("An operation needs verification before synchronization can continue.")
    );
}
#[test]
fn confirmed_download_distinguishes_completion_from_pending_drive_verification() {
    let message = item_verification(
        SynchronizationVerificationSource::Remote,
        Some(SynchronizationConfirmedAction::Download),
    );
    assert_eq!(
        message,
        format!(
            "{} {}",
            gettext("Download confirmed."),
            gettext("Waiting to check the copy on Drive."),
        )
    );
}

#[test]
fn unsupported_download_explains_the_missing_evidence() {
    use drivesync_engine::{
        SynchronizationIssue, SynchronizationItem, SynchronizationProjectionIssue,
    };
    let file = "ORIENTAÇÕES/Responsáveis por seção.docx";
    let status = SynchronizationStatus {
        work: Default::default(),
        pending: None,
        account_id: drivesync_engine::AccountId("account".into()),
        state: SynchronizationState::Waiting,
        activity: SynchronizationActivity::None,
        current_item: Some(SynchronizationItem {
            display_name: None,
            item_id: None,
            local_path: Some(file.into()),
            remote_id: None,
        }),
        current_operation: None,
        progress: None,
        verification: None,
        issue: Some(SynchronizationIssue {
            kind: SynchronizationIssueKind::Unsupported(Some(
                SynchronizationProjectionIssue::MissingRemoteContentEvidence,
            )),
            retryable: false,
        }),
        updated_at: drivesync_engine::Timestamp { unix_millis: 0 },
    };
    let message = description(&status);
    assert!(!message.contains(file));
    assert!(message.contains(&gettext("Drive did not provide the information needed to verify a download. The local file was kept.")));
}
