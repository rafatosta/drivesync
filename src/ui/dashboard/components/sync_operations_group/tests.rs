use super::*;

fn item(name: &str) -> OperationData {
    OperationData {
        item: name.into(),
        description: "Downloading file".into(),
        icon: "folder-download-symbolic",
        fraction: None,
        measurement: String::new(),
        percent: String::new(),
        transfer_active: false,
        speed: String::new(),
        detail: "Collecting information".into(),
    }
}

#[test]
#[ignore = "requires an isolated GTK display"]
fn only_the_first_operation_is_presented_and_empty_state_is_explicit() {
    adw::init().unwrap();
    let group = SyncOperationsGroup::new();
    assert!(group.widget.is_visible());
    assert!(group.state.is_visible());
    assert!(!group.list.is_visible());
    let mut current = None;
    present(
        &group.list,
        &group.state,
        &mut current,
        Some(('a', item("first"))),
    );
    assert!(group.list.is_visible());
    assert!(!group.state.is_visible());
    assert!(group.list.first_child().is_some());
    assert_eq!(current.as_ref().unwrap().1.item_text(), "first");
    present(
        &group.list,
        &group.state,
        &mut current,
        Some(('a', item("changed"))),
    );
    assert!(group.list.first_child().is_some());
    assert_eq!(current.as_ref().unwrap().1.item_text(), "changed");
    present(
        &group.list,
        &group.state,
        &mut current,
        Some(('b', item("second"))),
    );
    assert!(group.list.first_child().is_some());
    assert_eq!(current.as_ref().unwrap().1.item_text(), "second");
    present(&group.list, &group.state, &mut current, None);
    assert!(group.list.first_child().is_none());
    assert!(!group.list.is_visible());
    assert!(group.state.is_visible());
    assert_eq!(group.state.label(), gettext("No operations at the moment."));
    assert!(group.widget.is_visible());
}
