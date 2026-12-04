use super::*;

fn progress(unit: Unit, processed: u64, total: Option<u64>) -> Progress {
    Progress {
        coverage: Coverage::Partial,
        primary: Some(Quantity {
            unit,
            processed,
            total,
        }),
        quantities: vec![],
    }
}

#[test]
fn only_running_file_effects_are_relevant() {
    for kind in [
        ActionKind::Download,
        ActionKind::Upload,
        ActionKind::Rename,
        ActionKind::Move,
        ActionKind::Trash,
        ActionKind::CreateFolder,
        ActionKind::ProjectShortcut,
    ] {
        assert!(relevant(kind, ActivityState::Running, [].into_iter()));
        assert!(!relevant(
            kind,
            ActivityState::Finished(Outcome::Completed),
            [(StepKind::Transfer, ActivityState::Running)].into_iter()
        ));
        assert!(relevant(
            kind,
            ActivityState::Waiting(WaitReason::Response),
            [(
                StepKind::Transfer,
                ActivityState::Waiting(WaitReason::Response)
            )]
            .into_iter()
        ));
    }
    for kind in [
        ActionKind::CheckLocal,
        ActionKind::CheckRemote,
        ActionKind::Analyze,
        ActionKind::Verify,
        ActionKind::Recover,
        ActionKind::RecordConflict,
        ActionKind::UpdateInformation,
        ActionKind::ReadInformation,
    ] {
        assert!(!relevant(kind, ActivityState::Running, [].into_iter()));
    }
    assert!(!relevant(
        ActionKind::Upload,
        ActivityState::Waiting(WaitReason::Queue),
        [].into_iter()
    ));
}

#[test]
fn transfer_progress_uses_only_compatible_valid_quantities() {
    for (kind, unit) in [
        (ActionKind::Download, Unit::BytesReceived),
        (ActionKind::Upload, Unit::BytesSubmitted),
        (ActionKind::Upload, Unit::BytesSubmittedThisAttempt),
    ] {
        let q = transfer_quantity(kind, &progress(unit, 20, Some(100))).unwrap();
        assert_eq!(fraction(q), Some(0.2));
        assert_eq!(
            fraction(transfer_quantity(kind, &progress(unit, 0, Some(100))).unwrap()),
            Some(0.0)
        );
        for total in [None, Some(0), Some(10)] {
            assert_eq!(
                fraction(transfer_quantity(kind, &progress(unit, 20, total)).unwrap()),
                None
            );
        }
        assert!(transfer_quantity(kind, &progress(Unit::BytesHashed, 20, Some(100))).is_none());
    }
    assert!(transfer_quantity(
        ActionKind::Rename,
        &progress(Unit::BytesReceived, 20, Some(100))
    )
    .is_none());
}

#[test]
fn transfer_phases_do_not_reuse_speed_or_fake_overall_progress() {
    for (kind, unit) in [
        (ActionKind::Download, Unit::BytesReceived),
        (ActionKind::Upload, Unit::BytesSubmitted),
    ] {
        let measured = progress(unit, 20, Some(100));
        let (fraction, text, speed) = transfer_measurement(
            kind,
            Some((&measured, ActivityState::Running, Some(1_000))),
            None,
        );
        assert_eq!(fraction, Some(0.2));
        assert!(!text.is_empty());
        assert!(speed.contains("/s"));
        let (fraction, text, speed) = transfer_measurement(
            kind,
            Some((
                &measured,
                ActivityState::Waiting(WaitReason::Response),
                Some(1_000),
            )),
            None,
        );
        assert_eq!(fraction, Some(0.2));
        assert!(!text.is_empty());
        assert!(speed.is_empty());
        let (fraction, text, speed) = transfer_measurement(kind, None, Some(&measured));
        assert_eq!(fraction, None);
        assert!(!text.is_empty());
        assert!(!text.contains('%'));
        assert!(speed.is_empty());
        let unknown = progress(unit, 20, None);
        let (fraction, text, speed) = transfer_measurement(
            kind,
            Some((&unknown, ActivityState::Running, None)),
            Some(&measured),
        );
        assert_eq!(fraction, None);
        assert!(!text.is_empty());
        assert!(!text.contains('%'));
        assert!(speed.is_empty());
        let unmeasured = Progress {
            coverage: Coverage::Unavailable,
            primary: None,
            quantities: vec![],
        };
        let (_, text, _) = transfer_measurement(
            kind,
            Some((&unmeasured, ActivityState::Running, None)),
            Some(&measured),
        );
        assert!(
            text.is_empty(),
            "a new transfer cannot inherit the last transfer's bytes"
        );
    }
}

#[test]
fn account_context_is_optional() {
    let title = description(ActionKind::Download, None);
    assert_eq!(title, labels::action(ActionKind::Download));
    assert_eq!(
        description(ActionKind::Download, Some("Personal")),
        format!("{title} · Personal")
    );
}
