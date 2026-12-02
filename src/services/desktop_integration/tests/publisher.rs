use super::*;

#[test]
fn publication_ignores_redundant_updates_and_keeps_revisions_monotonic() {
    let content = sample_content(false);
    let mut store = publisher_impl::SnapshotStore::new(content.clone());
    assert_eq!(store.current().revision, 1);
    assert!(store.replace(content.clone()).is_none());
    assert_eq!(store.current().revision, 1);

    let mut changed = content.clone();
    changed.state = "synced".into();
    let published = store.replace(changed.clone()).unwrap();
    assert_eq!(published.revision, 2);
    assert!(published.updated_at_ms > 0);
    assert!(store.replace(changed).is_none());
    assert_eq!(store.current().revision, 2);
}
