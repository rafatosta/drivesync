use super::*;
#[test]
#[ignore = "Requires an isolated GTK display"]
fn duplicate_rename_page_contract_and_states() {
    adw::init().unwrap();
    crate::core::i18n::init();
    if let Ok(dir) = std::env::var("DRIVESYNC_PREVIEW_LOCALEDIR") {
        gettextrs::bindtextdomain("drivesync", dir).unwrap();
    }
    gtk::Settings::default()
        .unwrap()
        .set_gtk_enable_animations(false);
    let occurrence = DuplicateOccurrence {
        id: "folder/duplicate.txt".into(),
        name: "duplicate.txt".into(),
        folder: Some("Test folder".into()),
        complete: true,
        files: vec![
            DuplicateFile {
                id: "a".into(),
                name: "duplicate.txt".into(),
                size: Some(2400),
                modified_millis: Some(1795847100000),
            },
            DuplicateFile {
                id: "b".into(),
                name: "duplicate.txt".into(),
                size: Some(5800),
                modified_millis: Some(1796020920000),
            },
        ],
    };
    let navigation = adw::NavigationView::new();
    navigation.add(&adw::NavigationPage::new(
        &gtk::Box::new(gtk::Orientation::Vertical, 0),
        "Pending items",
    ));
    let component = RenamePage::new(occurrence, &navigation);
    let window = adw::Window::builder()
        .default_width(700)
        .default_height(900)
        .content(&navigation)
        .build();
    window.present();
    navigation.push(&component.page);
    gtk::glib::MainContext::default().block_on(gtk::glib::timeout_future(
        std::time::Duration::from_millis(300),
    ));
    assert_eq!(component.request().unwrap().mode, RenameMode::Automatic);
    assert!(!component.rename.is_sensitive());
    fn find(widget: &gtk::Widget, name: &str) -> Option<gtk::CheckButton> {
        if widget.widget_name() == name {
            return widget.clone().downcast().ok();
        }
        let mut child = widget.first_child();
        while let Some(current) = child {
            if let Some(found) = find(&current, name) {
                return Some(found);
            }
            child = current.next_sibling();
        }
        None
    }
    find(component.controls.upcast_ref(), "duplicate-rename-file-1")
        .unwrap()
        .set_active(true);
    assert_eq!(component.request().unwrap().file_id, "b");
    find(component.controls.upcast_ref(), "duplicate-rename-file-0")
        .unwrap()
        .set_active(true);
    let original = component.request().unwrap();
    component.custom.set_active(true);
    component.entry.set_text("chosen.txt");
    component.set_preview(RenamePreview {
        request: original,
        names: vec![
            ("a".into(), "duplicate (1).txt".into()),
            ("b".into(), "duplicate.txt".into()),
        ],
    });
    assert!(
        !component.rename.is_sensitive(),
        "outdated automatic preview must be rejected"
    );
    let request = component.request().unwrap();
    assert_eq!(request.mode, RenameMode::Custom("chosen.txt".into()));
    component.set_preview(RenamePreview {
        request: request.clone(),
        names: vec![
            ("a".into(), "chosen.txt".into()),
            ("b".into(), "duplicate.txt".into()),
        ],
    });
    assert!(component.rename.is_sensitive());
    let received = Rc::new(RefCell::new(None));
    component.connect_rename_requested({
        let received = received.clone();
        move |request| *received.borrow_mut() = Some(request)
    });
    component.rename.emit_clicked();
    assert_eq!(*received.borrow(), Some(request));
    assert!(!component.page.can_pop());
    assert!(!component.cancel.is_sensitive());
    component.set_state(RenameState::Failed("Controlled failure".into()));
    assert!(component.page.can_pop());
    assert_eq!(component.feedback.text(), "Controlled failure");
    component.automatic.set_active(true);
    let request = component.request().unwrap();
    component.set_preview(RenamePreview {
        request,
        names: vec![
            ("a".into(), "duplicate (1).txt".into()),
            ("b".into(), "duplicate.txt".into()),
        ],
    });
    gtk::glib::MainContext::default().block_on(gtk::glib::timeout_future(
        std::time::Duration::from_millis(300),
    ));
    assert!(component.page.is_mapped());
    assert_eq!(component.page.width(), navigation.width());
    assert_eq!(component.page.height(), navigation.height());
    if let Ok(dir) = std::env::var("DRIVESYNC_GUI_CAPTURES") {
        let root = component.page.root().and_downcast::<gtk::Window>().unwrap();
        let child = root.child().unwrap();
        child.allocate(root.width(), root.height(), -1, None);
        gtk::glib::MainContext::default().block_on(gtk::glib::timeout_future(
            std::time::Duration::from_millis(100),
        ));
        let snapshot = gtk::Snapshot::new();
        let shade = if adw::StyleManager::default().is_dark() {
            0.14
        } else {
            0.98
        };
        snapshot.append_color(
            &gtk::gdk::RGBA::new(shade, shade, shade, 1.0),
            &gtk::graphene::Rect::new(0.0, 0.0, root.width() as f32, root.height() as f32),
        );
        root.snapshot_child(&child, &snapshot);
        let node = snapshot
            .to_node()
            .expect("the page must render on a display with frame delivery");
        root.renderer()
            .unwrap()
            .render_texture(node, None)
            .save_to_png(format!("{dir}/duplicate-rename-page.png"))
            .unwrap();
    }
    component.connect_rename_requested({
        let component = Rc::downgrade(&component);
        move |_| {
            component
                .upgrade()
                .unwrap()
                .set_state(RenameState::Succeeded);
        }
    });
    component.rename.emit_clicked();
    assert_ne!(
        navigation.visible_page().unwrap().widget_name(),
        "duplicate-name-resolution"
    );
    window.close();
}
