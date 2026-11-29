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
    assert!(m.busy && m.fraction.is_none());
    p.primary.as_mut().unwrap().total = Some(100);
    assert_eq!(Measurement::from_progress(&p, None).fraction, Some(0.64));
    p.primary.as_mut().unwrap().processed = 100;
    assert_eq!(Measurement::from_progress(&p, None).fraction, Some(1.0));
    p.primary = None;
    p.coverage = Coverage::Indeterminate;
    assert!(Measurement::from_progress(&p, None).fraction.is_none());
    p.coverage = Coverage::Unavailable;
    let m = Measurement::from_progress(&p, None);
    assert!(!m.busy && m.text.is_empty());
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
    let view = AccountView {
        account: drivesync_engine::AccountId("fixture".into()),
        revision: 1,
        state: State {
            functional: Functional::Synchronizing,
            lifecycle: Lifecycle::Active,
            operational: Operational::Working,
            convergence: Convergence::Unverified,
            available: true,
            attention: Attention {
                conflicts: 2,
                ..Default::default()
            },
            summary: Summary::Synchronizing,
        },
        root: None,
    };
    card.update(&view);
    let f = &card.featured;
    assert!(f.widget.is_ancestor(&card.active.widget));
    let summary_card = card.widget.first_child().unwrap();
    assert!(!f.widget.is_ancestor(&summary_card));
    let title = f.title.clone();
    let key = [1, 2, 3, 4, 5];
    let sample = |kind, stage, progress| ActionText {
        title: labels::action(kind),
        item: "Relatório anual de acompanhamento da sincronização.pdf".into(),
        stage: labels::stage(stage),
        progress,
    };
    for kind in [
        ActionKind::CheckLocal,
        ActionKind::CheckRemote,
        ActionKind::Analyze,
        ActionKind::Upload,
        ActionKind::CreateFolder,
        ActionKind::Rename,
        ActionKind::Move,
        ActionKind::Trash,
        ActionKind::Recover,
        ActionKind::RecordConflict,
    ] {
        f.update(Some((
            key,
            sample(kind, StepKind::Prepare, Measurement::default()),
        )));
        assert_eq!(f.title.text(), labels::action(kind));
    }
    for step in [
        StepKind::CheckDestination,
        StepKind::Transfer,
        StepKind::VerifyIntegrity,
        StepKind::Persist,
        StepKind::AwaitConfirmation,
        StepKind::AwaitResource,
    ] {
        f.update(Some((
            key,
            sample(ActionKind::Download, step, Measurement::default()),
        )));
        assert_eq!(f.title, title);
        assert_eq!(f.title.text(), labels::action(ActionKind::Download));
        assert_eq!(f.stage.text(), labels::stage(step));
        assert!(!f.indicator.bar.is_visible());
    }
    set(&card.context, &metric("Active actions", 3));
    let actions = || {
        vec![
            (
                [2; 5],
                labels::action(ActionKind::CheckLocal),
                labels::stage(StepKind::ReadLocal),
            ),
            (
                [3; 5],
                labels::action(ActionKind::CheckRemote),
                labels::stage(StepKind::ReadRemote),
            ),
        ]
    };
    card.active.update(actions());
    card.active.expander.set_expanded(true);
    let original = card.active.rows.borrow()[&[2; 5]].clone();
    card.active.update(actions());
    assert_eq!(card.active.rows.borrow()[&[2; 5]], original);
    let mut progress = Progress {
        coverage: Coverage::Determined,
        primary: Some(Quantity {
            unit: Unit::BytesReceived,
            processed: 0,
            total: Some(100_000_000),
        }),
        quantities: vec![],
    };
    let start = std::time::Instant::now();
    for i in 1..=1000 {
        progress.primary.as_mut().unwrap().processed = i * 64_000;
        f.update(Some((
            key,
            sample(
                ActionKind::Download,
                StepKind::Transfer,
                Measurement::from_progress(&progress, Some(8_200_000)),
            ),
        )));
    }
    eprintln!("1000 GTK progress updates: {:?}", start.elapsed());
    assert_eq!(f.indicator.bar.fraction(), 0.64);

    for (theme, width) in [("light", 360), ("dark", 760)] {
        adw::StyleManager::default().set_color_scheme(if theme == "dark" {
            adw::ColorScheme::ForceDark
        } else {
            adw::ColorScheme::ForceLight
        });
        let window = gtk::Window::builder().child(&card.widget).build();
        window.set_default_size(width, 400);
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
                .save_to_png(format!("{dir}/{theme}.png"))
                .unwrap();
        }
        window.set_child(gtk::Widget::NONE);
        window.close();
    }
    card.update(&view);
    assert!(!f.widget.is_visible());
    assert!(card.attention.is_visible());
    let mut view = view;
    for (summary, convergence) in [
        (Summary::Starting, Convergence::Unverified),
        (Summary::Waiting, Convergence::Pending),
        (Summary::Unverified, Convergence::Stale),
        (Summary::NeedsAttention, Convergence::CannotConfirm),
        (Summary::Unavailable, Convergence::CannotConfirm),
        (Summary::Stopping, Convergence::CannotConfirm),
        (Summary::Stopped, Convergence::CannotConfirm),
        (Summary::Synchronized, Convergence::Confirmed),
    ] {
        view.state.summary = summary;
        view.state.convergence = convergence;
        card.update(&view);
        assert_eq!(card.title.text(), labels::summary(summary));
        assert_eq!(card.context.text(), labels::convergence(convergence));
        assert!(!f.widget.is_visible());
    }
}
