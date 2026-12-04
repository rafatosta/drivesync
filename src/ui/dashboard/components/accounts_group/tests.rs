use super::*;
use std::{cell::RefCell, rc::Rc};

fn account(id: &str, health: SyncHealth, storage: Option<StorageUsageData>) -> AccountHealthData {
    AccountHealthData {
        id: id.into(),
        display_name: format!("Long account name <{id}> with additional identification"),
        provider_name: format!("Provider {id} with a long identification"),
        provider_icon_svg: None,
        health,
        storage,
    }
}

#[test]
#[ignore = "requires an isolated GTK display"]
fn account_health_list_visual_fixture() {
    adw::init().unwrap();
    let activated = Rc::new(RefCell::new(Vec::new()));
    let list = AccountsGroup::new({
        let activated = activated.clone();
        move |id| activated.borrow_mut().push(id.to_string())
    });
    let window = gtk::Window::builder()
        .default_width(420)
        .child(&list.widget)
        .build();
    window.present();
    assert_eq!(list.empty.label(), gettext("Loading accounts…"));
    list.weak_unavailable()();
    assert_eq!(list.empty.label(), gettext("Accounts are unavailable."));
    for theme in [adw::ColorScheme::ForceLight, adw::ColorScheme::ForceDark] {
        adw::StyleManager::default().set_color_scheme(theme);
        list.update(vec![]);
        assert_eq!(list.empty.label(), gettext("No accounts are linked."));
        assert!(list.empty.is_visible());
        assert!(!list.list.is_visible());
        let mut first = account(
            "a",
            SyncHealth::Healthy,
            Some(StorageUsageData {
                used_bytes: 6_300_000_000,
                total_bytes: Some(15_000_000_000),
            }),
        );
        let second = account(
            "b",
            SyncHealth::Pending,
            Some(StorageUsageData {
                used_bytes: 12,
                total_bytes: None,
            }),
        );
        let third = account("c", SyncHealth::NeedsAttention, None);
        let fourth = account(
            "d",
            SyncHealth::InitialSync,
            Some(StorageUsageData {
                used_bytes: 0,
                total_bytes: Some(0),
            }),
        );
        let mut second = second;
        second.provider_icon_svg = Some("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"32\" height=\"32\"><circle cx=\"16\" cy=\"16\" r=\"12\" fill=\"blue\"/></svg>".into());
        list.update(vec![first.clone()]);
        let original = list.rows.borrow()["a"].widget.clone();
        list.update(vec![
            first.clone(),
            second.clone(),
            third.clone(),
            fourth.clone(),
        ]);
        {
            let rows = list.rows.borrow();
            assert_eq!(rows.len(), 4);
            assert_eq!(rows["a"].widget, original);
            assert!(rows["a"].storage.is_visible());
            assert!(rows["a"].progress.is_visible());
            assert!((rows["a"].progress.fraction() - 0.42).abs() < 0.0001);
            assert!(rows["b"].storage.is_visible());
            assert!(!rows["b"].progress.is_visible());
            assert!(!rows["c"].storage.is_visible());
            assert!(!rows["d"].progress.is_visible());
            for data in [&first, &second, &third, &fourth] {
                assert_eq!(
                    rows[&data.id].health.label(),
                    gettext(data.health.presentation().0)
                );
            }
        }
        for index in 0..4 {
            list.list
                .emit_by_name::<()>("row-activated", &[&list.list.row_at_index(index).unwrap()]);
        }
        assert_eq!(activated.borrow().as_slice(), ["a", "b", "c", "d"]);
        activated.borrow_mut().clear();
        first.health = SyncHealth::Pending;
        list.update(vec![second.clone(), first.clone(), fourth.clone()]);
        assert_eq!(list.rows.borrow()["a"].widget, original);
        assert_eq!(original.index(), 1);
        assert!(!list.rows.borrow().contains_key("c"));
        list.update(vec![second, first, fourth]);
        assert_eq!(list.rows.borrow()["a"].widget, original);
        list.list.emit_by_name::<()>("row-activated", &[&original]);
        assert_eq!(activated.borrow().as_slice(), ["a"]);
        activated.borrow_mut().clear();
        assert!(original.activate());
        assert_eq!(activated.borrow().as_slice(), ["a"]);
        activated.borrow_mut().clear();
    }
    window.close();
}
