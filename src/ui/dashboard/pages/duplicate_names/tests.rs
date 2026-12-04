use super::*;
#[test]
#[ignore = "Requires an isolated GTK display"]
fn duplicate_problem_rows_open_their_own_occurrence() {
    adw::init().unwrap();
    gtk::Settings::default()
        .unwrap()
        .set_gtk_enable_animations(false);
    let rows = ["first.txt", "second.txt"].map(|name| DuplicateOccurrence {
        id: name.into(),
        name: name.into(),
        folder: Some("folder".into()),
        complete: false,
        files: vec![DuplicateFile {
            id: format!("{name}:file"),
            name: name.into(),
            size: None,
            modified_millis: None,
        }],
    });
    let navigation = adw::NavigationView::new();
    let group = build(rows.into(), &navigation);
    navigation.add(&adw::NavigationPage::new(&group, "Pending items"));
    let window = adw::Window::builder()
        .default_width(700)
        .default_height(900)
        .content(&navigation)
        .build();
    window.present();
    fn collect(widget: &gtk::Widget, rows: &mut Vec<adw::ActionRow>) {
        if let Ok(row) = widget.clone().downcast::<adw::ActionRow>() {
            rows.push(row);
        }
        let mut child = widget.first_child();
        while let Some(current) = child {
            collect(&current, rows);
            child = current.next_sibling();
        }
    }
    fn resolve(widget: &gtk::Widget) -> Option<gtk::Button> {
        if widget.widget_name() == "duplicate-name-resolve" {
            return widget.clone().downcast().ok();
        }
        let mut child = widget.first_child();
        while let Some(current) = child {
            if let Some(button) = resolve(&current) {
                return Some(button);
            }
            child = current.next_sibling();
        }
        None
    }
    let mut rows = Vec::new();
    collect(group.upcast_ref(), &mut rows);
    assert_eq!(rows.len(), 2);
    for row in rows {
        resolve(row.upcast_ref()).unwrap().emit_clicked();
        gtk::glib::MainContext::default().block_on(gtk::glib::timeout_future(
            std::time::Duration::from_millis(100),
        ));
        let page = navigation.visible_page().unwrap();
        assert_eq!(page.widget_name(), "duplicate-name-resolution");
        let mut files = Vec::new();
        collect(page.upcast_ref(), &mut files);
        assert!(
            files.iter().any(|file| file.title() == row.title()),
            "page must show the selected occurrence"
        );
        assert!(navigation.pop());
        gtk::glib::MainContext::default().block_on(gtk::glib::timeout_future(
            std::time::Duration::from_millis(50),
        ));
    }
    window.close();
}
#[test]
fn presentation_groups_known_paths_but_never_joins_unknown_parents() {
    use drivesync_engine::{
        models::{DateTime, RemoteId},
        SynchronizationIssue, SynchronizationItem,
    };
    let pending = |id: &str, path: Option<&str>| SynchronizationPending {
        item: SynchronizationItem {
            item_id: None,
            remote_id: Some(RemoteId(id.into())),
            local_path: path.map(Into::into),
            display_name: Some("duplicate.txt".into()),
        },
        issue: SynchronizationIssue {
            kind: SynchronizationIssueKind::Unsupported(Some(
                SynchronizationProjectionIssue::NameCollision,
            )),
            retryable: false,
        },
        since: DateTime { unix_millis: 0 },
        missing: vec![],
    };
    let rows = occurrences(&[
        pending("a", Some("one/duplicate.txt")),
        pending("b", Some("one/duplicate.txt")),
        pending("c", Some("two/duplicate.txt")),
        pending("d", None),
        pending("e", None),
    ]);
    assert_eq!(rows.len(), 4);
    assert_eq!(
        rows.iter()
            .find(|row| row.folder.as_deref() == Some("one"))
            .unwrap()
            .files
            .len(),
        2
    );
    assert!(rows
        .iter()
        .all(|row| !row.complete && row.files.iter().all(|file| file.size.is_none())));
}
