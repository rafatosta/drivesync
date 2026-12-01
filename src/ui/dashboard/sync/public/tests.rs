use super::*;
use std::cell::Cell;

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
    let m = card::measurement(ActionKind::Download, &p, None, true);
    assert!(m.fraction.is_none());
    p.primary.as_mut().unwrap().total = Some(100);
    assert_eq!(
        card::measurement(ActionKind::Download, &p, None, true).fraction,
        Some(0.64)
    );
    p.primary.as_mut().unwrap().processed = 100;
    assert_eq!(
        card::measurement(ActionKind::Download, &p, None, true).fraction,
        Some(1.0)
    );
    p.primary = None;
    p.coverage = Coverage::Indeterminate;
    assert!(card::measurement(ActionKind::Download, &p, None, true)
        .fraction
        .is_none());
    p.coverage = Coverage::Unavailable;
    let m = card::measurement(ActionKind::Download, &p, None, true);
    assert!(m.fraction.is_none() && m.text.is_empty());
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
        let presentation = card::CardText::from_state(&sample);
        assert!(!presentation.item.is_empty());
        assert!(
            gtk::IconTheme::for_display(&gtk::gdk::Display::default().unwrap())
                .has_icon(presentation.icon)
        );
        card.render_summary(&sample, None);
        assert_eq!(card.title.text(), presentation.title);
        assert!(card.progress.is_visible());
        assert_eq!(card.progress.opacity(), 1.0);
        assert!(!card.measurement.text().is_empty());
    }
    for kind in [
        ActionKind::Prepare,
        ActionKind::ReadInformation,
        ActionKind::UpdateInformation,
        ActionKind::ProjectShortcut,
        ActionKind::RecordConflict,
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
            icon: card::icon(kind),
            title: labels::action(kind),
            item: "File".into(),
            progress: card::CardMeasurement::default(),
        };
        assert!(
            gtk::IconTheme::for_display(&gtk::gdk::Display::default().unwrap())
                .has_icon(sample.icon),
            "{}",
            sample.icon
        );
        card.render_summary(&state, Some(&sample));
        assert_eq!(card.title.text(), labels::action(kind));
        assert!(card.progress.is_visible());
    }
    let mut text = card::CardText {
        icon: "edit-find-symbolic",
        title: labels::action(ActionKind::CheckRemote),
        item: "Example folder".into(),
        progress: card::CardMeasurement::default(),
    };
    card.render_summary(&state, Some(&text));
    assert_eq!(card.title.text(), labels::action(ActionKind::CheckRemote));

    assert!(card.progress.is_visible());
    assert!(card.indeterminate.active.get());
    text.progress.fraction = Some(0.4);
    card.render_summary(&state, Some(&text));
    assert_eq!(card.progress.fraction(), 0.4);
    assert!(!card.indeterminate.active.get());
    let summary = card.widget.first_child().unwrap();
    let body = summary.first_child().unwrap();
    assert_eq!(body.first_child().unwrap(), card.icon.parent().unwrap());
    assert_eq!(card.title.next_sibling().unwrap(), card.item);
    assert_eq!(
        card.item.next_sibling().unwrap(),
        card.progress_content.parent().unwrap()
    );
    assert_eq!(
        card.progress.parent().unwrap().next_sibling().unwrap(),
        card.measurement.parent().unwrap().parent().unwrap()
    );
    card.widget.remove(&summary);
    let layout = gtk::Box::new(gtk::Orientation::Vertical, 12);
    layout.add_css_class("background");
    layout.append(&summary);
    let following = gtk::Label::new(Some("Following component"));
    following.set_ellipsize(gtk::pango::EllipsizeMode::End);
    following.set_width_chars(1);
    layout.append(&following);
    let window = gtk::Window::builder()
        .child(&layout)
        .default_width(620)
        .build();
    window.present();
    let end = std::time::Instant::now() + std::time::Duration::from_millis(250);
    while std::time::Instant::now() < end {
        while gtk::glib::MainContext::default().iteration(false) {}
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let settings = gtk::Settings::default().unwrap();
    let original_font = settings.property::<String>("gtk-font-name");
    let animations = settings.property::<bool>("gtk-enable-animations");
    settings.set_property("gtk-enable-animations", false);
    let style = adw::StyleManager::default();
    let original_scheme = style.color_scheme();
    let settle = || {
        let end = std::time::Instant::now() + std::time::Duration::from_millis(250);
        while std::time::Instant::now() < end {
            while gtk::glib::MainContext::default().iteration(false) {}
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        if gtk::gdk::Display::default()
            .unwrap()
            .type_()
            .name()
            .contains("Broadway")
        {
            let width = window.default_width();
            let height = layout.measure(gtk::Orientation::Vertical, width).1;
            layout.allocate(width, height, -1, None);
        }
        assert!(layout.height() > 0);
    };
    for font in ["Sans 11", "Sans 20"] {
        settings.set_property("gtk-font-name", font);
        for scheme in [adw::ColorScheme::ForceLight, adw::ColorScheme::ForceDark] {
            style.set_color_scheme(scheme);
            for width in [280, 620] {
                window.set_default_size(width, -1);
                card.render_summary(&state, None);
                settle();
                let height = summary.height();
                let positions = || {
                    [
                        &card.icon.clone().upcast::<gtk::Widget>(),
                        &card.title.clone().upcast(),
                        &card.item.clone().upcast(),
                        &card.measurement.clone().upcast(),
                        &card.progress.clone().upcast(),
                        &following.clone().upcast(),
                    ]
                    .map(|widget| widget.compute_bounds(&layout).unwrap().y())
                };
                let baseline = positions();
                let sizes = || {
                    [
                        card.icon.height(),
                        card.title.height(),
                        card.item.height(),
                        card.progress.height(),
                        card.measurement.height(),
                        card.progress_content.height(),
                        card.progress.parent().unwrap().height(),
                        card.measurement
                            .parent()
                            .unwrap()
                            .parent()
                            .unwrap()
                            .height(),
                    ]
                };
                let base_sizes = sizes();
                for summary_state in [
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
                    sample.summary = summary_state;
                    card.render_summary(&sample, None);
                    settle();
                    assert_eq!(summary.height(), height, "state={:?}, font={font}, width={width}, sizes={:?} baseline={base_sizes:?}", card.title.text(), sizes());
                    assert_eq!(positions(), baseline);
                }
                for (item, detail, fraction) in [
                    ("", "", None),
                    ("short.mp4", "44.1 MB of 75 MB · 59%", Some(0.588)),
                    (
                        &"very-long-file-name-".repeat(100),
                        &"1234567890 ".repeat(100),
                        None,
                    ),
                    ("line one\nline two\nline three", "", None),
                ] {
                    text.item = item.into();
                    text.progress.text = detail.into();
                    text.progress.secondary = detail.into();
                    text.progress.fraction = fraction;
                    card.render_summary(&state, Some(&text));
                    settle();
                    assert_eq!(summary.height(), height, "state={:?}, font={font}, width={width}, sizes={:?} baseline={base_sizes:?}", card.title.text(), sizes());
                    assert_eq!(positions(), baseline, "font={font}, width={width}");
                    assert_eq!(
                        card.item.tooltip_text().as_deref(),
                        (!item.is_empty()).then_some(item)
                    );
                    for region in [
                        card.icon.clone().upcast::<gtk::Widget>(),
                        card.title.clone().upcast(),
                        card.item.clone().upcast(),
                        card.progress.clone().upcast(),
                        card.measurement.clone().upcast(),
                    ] {
                        assert!(region.is_visible());
                        assert!(region.is_ancestor(&body));
                    }
                }
                if let Ok(dir) = std::env::var("DRIVESYNC_GUI_CAPTURES") {
                    text.item = "backup-2.zip".into();
                    text.title = gettext("Downloading file");
                    text.icon = "folder-download-symbolic";
                    text.progress = card::measurement(
                        ActionKind::Download,
                        &Progress {
                            coverage: Coverage::Partial,
                            primary: Some(Quantity {
                                unit: Unit::BytesReceived,
                                processed: 325_000_000,
                                total: Some(500_000_000),
                            }),
                            quantities: vec![],
                        },
                        Some(12_400_000),
                        true,
                    );
                    card.render_summary(&state, Some(&text));
                    settle();
                    let snapshot = gtk::Snapshot::new();
                    window.snapshot_child(&layout, &snapshot);
                    window
                        .renderer()
                        .unwrap()
                        .render_texture(snapshot.to_node().unwrap(), None)
                        .save_to_png(format!(
                            "{dir}/card-{scheme:?}-{width}-{}.png",
                            font.replace(' ', "-")
                        ))
                        .unwrap();
                }
                card.render_summary(&state, None);
                settle();
                assert_eq!(
                    summary.height(),
                    height,
                    "state={:?}, font={font}, width={width}, sizes={:?} baseline={base_sizes:?}",
                    card.title.text(),
                    sizes()
                );
                assert_eq!(positions(), baseline);
                assert!(!card.indeterminate.active.get());
                assert_eq!(card.progress.opacity(), 1.0);
            }
        }
    }
    settings.set_property("gtk-enable-animations", animations);
    settings.set_property("gtk-font-name", &original_font);
    style.set_color_scheme(original_scheme);
    card.render_summary(&state, Some(&text));
    settle();
    card.render_summary(&state, None);
    assert_eq!(
        card.title.text(),
        gettext("Synchronization status unavailable")
    );
    assert!(card.progress.is_visible());
    assert_eq!(card.progress.opacity(), 1.0);

    window.close();
}

#[test]
#[ignore = "Requires GTK display"]
fn attention_details_button_only_appears_after_synchronization_stops() {
    adw::init().unwrap();
    let card = AccountStatus::new();
    let summary = card.widget.first_child().unwrap();
    assert!(card.details.is_ancestor(&summary));
    assert!(!card.details.is_visible());
    let mut state = State {
        functional: Functional::Converged,
        lifecycle: Lifecycle::Active,
        operational: Operational::Idle,
        convergence: Convergence::Confirmed,
        available: true,
        attention: Attention::default(),
        summary: Summary::Synchronized,
    };
    for summary in [
        Summary::Synchronized,
        Summary::Checking,
        Summary::Unavailable,
    ] {
        state.summary = summary;
        card.render_summary(&state, None);
        assert!(!card.details.is_visible());
    }
    let idle_height = summary.measure(gtk::Orientation::Vertical, 620);
    state.summary = Summary::NeedsAttention;
    card.render_summary(&state, None);
    assert!(card.details.is_visible());
    assert_eq!(
        summary.measure(gtk::Orientation::Vertical, 620),
        idle_height
    );
    assert_eq!(card.progress_content.opacity(), 1.0);
    for summary_state in [
        Summary::Starting,
        Summary::Synchronizing,
        Summary::Checking,
        Summary::Waiting,
        Summary::Unavailable,
        Summary::Stopping,
        Summary::Stopped,
    ] {
        state.summary = summary_state;
        state.attention.conflicts = 1;
        state.attention.failures = 1;
        card.render_summary(&state, None);
        assert!(!card.details.is_visible());
        assert_eq!(card.progress_content.opacity(), 1.0);
    }
    state.attention = Attention::default();
    card.render_summary(&state, None);
    assert!(!card.details.is_visible());
    assert_eq!(card.progress_content.opacity(), 1.0);
}

#[test]
#[ignore = "Requires GTK display"]
fn header_problem_indicator_is_independent_of_card_visibility_and_operation_state() {
    adw::init().unwrap();
    let card = AccountStatus::new();
    let header = adw::HeaderBar::new();
    header.pack_end(&card.problem_indicator);
    card.widget.set_visible(false);
    let mut state = State {
        functional: Functional::Synchronizing,
        lifecycle: Lifecycle::Active,
        operational: Operational::Working,
        convergence: Convergence::Pending,
        available: true,
        attention: Attention::default(),
        summary: Summary::Synchronizing,
    };
    card.render_summary(&state, None);
    assert!(!card.problem_indicator.is_visible());
    state.attention.pending = 2;
    state.attention.unconfirmed_effects = true;
    state.summary = Summary::NeedsAttention;
    card.render_summary(&state, None);
    assert!(!card.problem_indicator.is_visible());
    state.summary = Summary::Synchronizing;
    state.attention = Attention::default();
    state.attention.conflicts = 1;
    card.render_summary(&state, None);
    assert!(card.problem_indicator.is_visible());
    assert!(!card.details.is_visible());
    assert!(card.problem_indicator.is_ancestor(&header));
    let activated = Rc::new(Cell::new(false));
    card.details.connect_clicked({
        let activated = activated.clone();
        move |_| activated.set(true)
    });
    card.problem_indicator.emit_clicked();
    assert!(activated.get());
    state.attention = Attention::default();
    state.attention.failures = 1;
    card.render_summary(&state, None);
    assert!(card.problem_indicator.is_visible());
    state.summary = Summary::NeedsAttention;
    card.render_summary(&state, None);
    assert!(card.problem_indicator.is_visible());
    state.attention = Attention::default();
    state.summary = Summary::Synchronized;
    card.render_summary(&state, None);
    assert!(!card.problem_indicator.is_visible());
}

#[test]
#[ignore = "Requires isolated GTK display"]
fn known_checking_without_featured_operation_activates_continuous_centered_card() {
    use std::{
        sync::Arc,
        time::{Duration, Instant},
    };
    adw::init().unwrap();
    let card = AccountStatus::new();
    let state = State {
        functional: Functional::Unavailable,
        lifecycle: Lifecycle::Active,
        operational: Operational::Working,
        convergence: Convergence::CannotConfirm,
        available: false,
        attention: Attention::default(),
        summary: Summary::Unavailable,
    };
    let account = drivesync_engine::AccountId("isolated-card-check".into());
    let mut root = RootView {
        updated: Instant::now(),
        audit_in_progress: true,
        root: drivesync_engine::models::SyncRootId("isolated-root".into()),
        account: account.clone(),
        session: 1,
        revision: 1,
        state: state.clone(),
        actions: vec![],
        featured: None,
        progress: Progress {
            coverage: Coverage::Indeterminate,
            primary: None,
            quantities: vec![],
        },
        pending: vec![],
        source_waits: vec![],
        unattached_steps: vec![],
        recent: vec![],
        audit: None,
    };
    let mut view = AccountView {
        account,
        revision: 1,
        state,
        root: Some(Arc::new(root.clone())),
    };
    let settings = card.progress.settings();
    let enabled = settings.is_gtk_enable_animations();
    settings.set_gtk_enable_animations(true);
    let window = gtk::Window::builder()
        .child(&card.widget)
        .default_width(620)
        .build();
    card.update(&view);
    assert_eq!(card.title.text(), gettext("Checking for changes"));
    assert_eq!(
        card.item.text(),
        gettext("Analyzing local and remote files")
    );
    assert_eq!(card.measurement.text(), gettext("Collecting information"));
    assert_eq!(card.measurement.xalign(), 0.5);
    assert_eq!(
        card.measurement.parent().unwrap().first_child().unwrap(),
        card.measurement
    );
    assert!(card.indeterminate.active.get());
    window.present();
    let initial = card.progress.fraction();
    let end = Instant::now() + Duration::from_millis(250);
    while Instant::now() < end {
        while gtk::glib::MainContext::default().iteration(false) {}
        view.revision += 1;
        card.update(&view);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        card.progress.fraction() > initial,
        "Engine updates must not reset the animation"
    );
    assert!(card.progress.is_visible());
    root.audit_in_progress = false;
    view.state.operational = Operational::Idle;
    view.root = Some(Arc::new(root));
    card.update(&view);
    assert_eq!(card.title.text(), labels::summary(Summary::Checking));
    assert!(card.indeterminate.active.get());
    view.state.available = true;
    view.state.convergence = Convergence::Confirmed;
    for operational in [
        Operational::Idle,
        Operational::Working,
        Operational::Waiting,
    ] {
        view.state.operational = operational;
        card.update(&view);
        assert_eq!(card.title.text(), labels::summary(Summary::Synchronized));
        assert!(!card.indeterminate.active.get());
        assert_eq!(card.progress.fraction(), 1.0);
    }
    window.close();
    settings.set_gtk_enable_animations(enabled);
}
