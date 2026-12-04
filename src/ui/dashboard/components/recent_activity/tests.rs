use super::*;

#[test]
fn global_entries_name_their_source_account() {
    let entry = RecentActivityEntry {
        account: Some(AccountId("backups".into())),
        account_name: Some("Backups".into()),
        activity: RecentActivity {
            kind: RecentActivityKind::Upload,
            name: "draft.docx".into(),
            size: None,
            confirmed_at: drivesync_engine::Timestamp { unix_millis: 0 },
        },
    };
    assert_eq!(
        activity_row_subtitle(&entry, 120_000),
        "Uploaded • Backups • 2 minutes ago"
    );
    assert_eq!(
        activity_row_subtitle(&RecentActivityEntry::account(entry.activity), 120_000),
        "Uploaded • 2 minutes ago"
    );
}

#[test]
#[ignore = "requires a GTK display"]
fn rows_preserve_literal_names_and_clear_when_the_account_changes() {
    adw::init().unwrap();
    let history = RecentActivityList::new();
    let entry = RecentActivityEntry::account(RecentActivity {
        kind: RecentActivityKind::Upload,
        name: "<draft>&.docx".into(),
        size: Some(0),
        confirmed_at: drivesync_engine::Timestamp { unix_millis: 0 },
    });
    history.show(Some(std::slice::from_ref(&entry)), &[], 120_000);
    let row = history
        .list
        .first_child()
        .and_downcast::<adw::ActionRow>()
        .unwrap();
    assert_eq!(row.title(), "<draft>&.docx");
    assert_eq!(row.subtitle().unwrap(), "Uploaded • 2 minutes ago");
    history.show(Some(std::slice::from_ref(&entry)), &[], 180_000);
    assert_eq!(history.list.first_child().unwrap(), row);
    assert_eq!(row.subtitle().unwrap(), "Uploaded • 3 minutes ago");
    history.clear();
    assert!(!history.widget.is_visible());
    assert!(history.list.first_child().is_none());
    history.show(Some(&[]), &[], 120_000);
    assert!(history.widget.is_visible());
    assert!(history.state.is_visible());
    assert!(!history.list.is_visible());
}
