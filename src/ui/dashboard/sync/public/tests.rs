use super::*;

#[test]
fn measured_stage_is_independent_of_action_completion() {
    let mut p = Progress {
        coverage: Coverage::Partial,
        primary: Some(Quantity {
            unit: Unit::BytesReceived,
            processed: 64,
            total: None,
        }),
        quantities: vec![],
    };
    let m = Measurement::from_progress(&p, None);
    assert!(m.fraction.is_none());
    p.primary.as_mut().unwrap().total = Some(100);
    assert_eq!(Measurement::from_progress(&p, None).fraction, Some(0.64));
    p.primary.as_mut().unwrap().processed = 100;
    assert_eq!(Measurement::from_progress(&p, None).fraction, Some(1.0));
    p.primary = None;
    p.coverage = Coverage::Indeterminate;
    assert!(Measurement::from_progress(&p, None).fraction.is_none());
    p.coverage = Coverage::Unavailable;
    let m = Measurement::from_progress(&p, None);
    assert!(m.fraction.is_none() && m.text.is_empty());
}

#[test]
fn remote_check_summary_requires_active_reading() {
    assert!(remote_check_in_progress(
        ActionKind::CheckRemote,
        ActivityState::Running,
        None
    ));
    assert!(remote_check_in_progress(
        ActionKind::CheckRemote,
        ActivityState::Running,
        Some(ActivityState::Running)
    ));
    for state in [
        ActivityState::Waiting(WaitReason::Authorization),
        ActivityState::Waiting(WaitReason::Retry),
        ActivityState::Finished(Outcome::Failed),
    ] {
        assert!(!remote_check_in_progress(
            ActionKind::CheckRemote,
            state,
            None
        ));
        assert!(!remote_check_in_progress(
            ActionKind::CheckRemote,
            ActivityState::Running,
            Some(state)
        ));
    }
    assert!(!remote_check_in_progress(
        ActionKind::Upload,
        ActivityState::Running,
        None
    ));
}

#[test]
fn remote_read_preserves_failures_and_conflicts_without_repeating_unavailable() {
    let state = State {
        functional: Functional::Synchronizing,
        lifecycle: Lifecycle::Active,
        operational: Operational::Working,
        convergence: Convergence::CannotConfirm,
        available: false,
        attention: Attention {
            conflicts: 2,
            failures: 1,
            ..Default::default()
        },
        summary: Summary::Unavailable,
    };
    let checking = conditions(&state);
    assert_eq!(
        checking,
        vec![metric("Conflicts", 2), metric("Failures", 1)]
    );
    assert!(!conditions(&state).contains(&gettext("Synchronization unavailable")));
}

#[test]
#[ignore = "Requires isolated GTK display"]
fn public_card_visual_fixture() {
    adw::init().unwrap();
    crate::core::i18n::init();
    if let Ok(dir) = std::env::var("DRIVESYNC_PREVIEW_LOCALEDIR") {
        gettextrs::bindtextdomain("drivesync", dir).unwrap();
    }
    let card = AccountStatus::new();
    let state = State {
        functional: Functional::Synchronizing,
        lifecycle: Lifecycle::Active,
        operational: Operational::Working,
        convergence: Convergence::CannotConfirm,
        available: false,
        attention: Attention::default(),
        summary: Summary::Unavailable,
    };
    for summary in [
        Summary::NotStarted,
        Summary::Starting,
        Summary::Synchronizing,
        Summary::Checking,
        Summary::Waiting,
        Summary::NeedsAttention,
        Summary::Synchronized,
        Summary::Unverified,
        Summary::Stopping,
        Summary::Stopped,
        Summary::Unavailable,
    ] {
        let mut sample = state.clone();
        sample.summary = summary;
        card.render_summary(&sample, None);
        assert_eq!(card.title.text(), labels::summary(summary));
        assert!(!card.progress.is_visible());
    }
    for kind in [
        ActionKind::CheckLocal,
        ActionKind::CheckRemote,
        ActionKind::Analyze,
        ActionKind::Upload,
        ActionKind::Download,
        ActionKind::CreateFolder,
        ActionKind::Move,
        ActionKind::Rename,
        ActionKind::Trash,
        ActionKind::Verify,
        ActionKind::Recover,
    ] {
        let sample = card::CardText {
            icon: "folder-sync-symbolic",
            title: labels::action(kind),
            item: "File".into(),
            progress: Measurement::default(),
        };
        card.render_summary(&state, Some(&sample));
        assert_eq!(card.title.text(), labels::action(kind));
        assert!(card.progress.is_visible());
    }
    let mut text = card::CardText {
        icon: "edit-find-symbolic",
        title: labels::action(ActionKind::CheckRemote),
        item: "Example folder".into(),
        progress: Measurement::default(),
    };
    card.render_summary(&state, Some(&text));
    assert_eq!(card.title.text(), labels::action(ActionKind::CheckRemote));

    assert!(card.progress.is_visible());
    assert!(card.indeterminate.get());
    text.progress.fraction = Some(0.4);
    card.render_summary(&state, Some(&text));
    assert_eq!(card.progress.fraction(), 0.4);
    assert!(!card.indeterminate.get());
    let summary = card.widget.first_child().unwrap();
    let body = summary.first_child().unwrap();
    assert_eq!(body.first_child().unwrap(), card.icon);
    assert_eq!(card.title.next_sibling().unwrap(), card.item);
    assert_eq!(card.item.next_sibling().unwrap(), card.progress);
    assert_eq!(card.progress.next_sibling().unwrap(), card.measurement);
    card.widget.remove(&summary);
    let window = gtk::Window::builder()
        .child(&summary)
        .default_width(620)
        .build();
    window.present();
    let end = std::time::Instant::now() + std::time::Duration::from_millis(250);
    while std::time::Instant::now() < end {
        while gtk::glib::MainContext::default().iteration(false) {}
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    if let Ok(dir) = std::env::var("DRIVESYNC_GUI_CAPTURES") {
        let snapshot = gtk::Snapshot::new();
        gtk::WidgetPaintable::new(Some(&window)).snapshot(
            &snapshot,
            window.width() as f64,
            window.height() as f64,
        );
        window
            .renderer()
            .unwrap()
            .render_texture(snapshot.to_node().unwrap(), None)
            .save_to_png(format!("{dir}/remote-check.png"))
            .unwrap();
    }
    card.render_summary(&state, None);
    assert_eq!(card.title.text(), labels::summary(Summary::Unavailable));
    assert!(!card.progress.is_visible());

    window.close();
}
