//! Home account summaries, independent of Engine and navigation.
use super::health::SyncHealth;
use adw::{gtk, prelude::*};
use gettextrs::gettext;
use std::{cell::RefCell, collections::HashMap, rc::Rc};

/// Remote usage only; a missing total does not imply unlimited capacity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StorageUsageData {
    pub used_bytes: u64,
    pub total_bytes: Option<u64>,
}

/// Presentation snapshot for a single linked account, keyed by stable ID.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountHealthData {
    pub id: String,
    pub display_name: String,
    pub provider_name: String,
    pub provider_icon_svg: Option<String>,
    pub health: SyncHealth,
    pub storage: Option<StorageUsageData>,
}

struct AccountHealthRow {
    widget: gtk::ListBoxRow,
    provider_icon: gtk::Box,
    name: gtk::Label,
    provider: gtk::Label,
    health_icon: gtk::Image,
    health: gtk::Label,
    storage: gtk::Box,
    progress: gtk::ProgressBar,
    usage: gtk::Label,
    data: Option<AccountHealthData>,
}

impl AccountHealthRow {
    fn new(data: AccountHealthData) -> Self {
        let widget = gtk::ListBoxRow::new();
        widget.set_activatable(true);
        widget.set_widget_name("account-health-row");
        let layout = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .margin_top(12)
            .margin_bottom(12)
            .margin_start(12)
            .margin_end(12)
            .build();
        let provider_icon = gtk::Box::new(gtk::Orientation::Vertical, 0);
        provider_icon.set_valign(gtk::Align::Center);
        layout.append(&provider_icon);
        let details = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(4)
            .hexpand(true)
            .build();
        let name = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["heading"])
            .build();
        let provider = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["dim-label"])
            .build();
        details.append(&name);
        details.append(&provider);
        let status = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let health_icon = gtk::Image::new();
        let health = gtk::Label::builder().xalign(0.0).wrap(true).build();
        status.append(&health_icon);
        status.append(&health);
        details.append(&status);
        let storage = gtk::Box::new(gtk::Orientation::Vertical, 4);
        let progress = gtk::ProgressBar::new();
        let usage = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .css_classes(["dim-label", "caption"])
            .build();
        storage.append(&progress);
        storage.append(&usage);
        details.append(&storage);
        layout.append(&details);
        let arrow = gtk::Image::from_icon_name("go-next-symbolic");
        arrow.add_css_class("dim-label");
        layout.append(&arrow);
        widget.set_child(Some(&layout));
        let mut row = Self {
            widget,
            provider_icon,
            name,
            provider,
            health_icon,
            health,
            storage,
            progress,
            usage,
            data: None,
        };
        row.update(data);
        row
    }

    fn update(&mut self, data: AccountHealthData) {
        if self.data.as_ref() == Some(&data) {
            return;
        }
        if self
            .data
            .as_ref()
            .is_none_or(|old| old.provider_icon_svg != data.provider_icon_svg)
        {
            if let Some(child) = self.provider_icon.first_child() {
                self.provider_icon.remove(&child);
            }
            let icon = data
                .provider_icon_svg
                .as_deref()
                .map(|svg| crate::ui::components::svg_icon(svg, 32))
                .unwrap_or_else(|| gtk::Image::from_icon_name("cloud-symbolic"));
            self.provider_icon.append(&icon);
        }
        self.name.set_label(&data.display_name);
        self.name.set_tooltip_text(Some(&data.display_name));
        self.provider.set_label(&data.provider_name);
        self.provider.set_tooltip_text(Some(&data.provider_name));
        let (title, _, icon, style, _) = data.health.presentation();
        self.health.set_label(&gettext(title));
        self.health_icon.set_icon_name(Some(icon));
        self.health_icon.remove_css_class("success");
        self.health_icon.remove_css_class("warning");
        if !style.is_empty() {
            self.health_icon.add_css_class(style);
        }
        self.storage.set_visible(data.storage.is_some());
        if let Some(storage) = &data.storage {
            let used = gtk::glib::format_size(storage.used_bytes);
            if let Some(total) = storage.total_bytes {
                let text = gettext("{used} of {total} used")
                    .replace("{used}", &used)
                    .replace("{total}", &gtk::glib::format_size(total));
                self.usage.set_label(&text);
                self.progress.set_visible(total > 0);
                if total > 0 {
                    self.progress
                        .set_fraction((storage.used_bytes as f64 / total as f64).clamp(0.0, 1.0));
                }
                self.progress
                    .update_property(&[gtk::accessible::Property::Label(&text)]);
            } else {
                self.usage
                    .set_label(&gettext("{used} used").replace("{used}", &used));
                self.progress.set_visible(false);
            }
        }
        self.data = Some(data);
    }
}

type Rows = Rc<RefCell<HashMap<String, AccountHealthRow>>>;

pub struct AccountHealthList {
    pub widget: gtk::Box,
    list: gtk::ListBox,
    empty: gtk::Label,
    rows: Rows,
}

impl AccountHealthList {
    pub fn new(navigate: impl Fn(&str) + 'static) -> Self {
        let widget = gtk::Box::new(gtk::Orientation::Vertical, 12);
        let title = gtk::Label::builder()
            .label(gettext("My accounts"))
            .xalign(0.0)
            .css_classes(["heading"])
            .build();
        widget.append(&title);
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .activate_on_single_click(true)
            .css_classes(["boxed-list"])
            .build();
        let rows: Rows = Rc::default();
        list.connect_row_activated({
            let rows = Rc::downgrade(&rows);
            move |_, activated| {
                let id = rows.upgrade().and_then(|rows| {
                    rows.borrow()
                        .iter()
                        .find(|(_, row)| row.widget == *activated)
                        .map(|(id, _)| id.clone())
                });
                if let Some(id) = id {
                    navigate(&id);
                }
            }
        });
        list.set_widget_name("account-health-list");
        list.set_visible(false);
        let empty = gtk::Label::builder()
            .label(gettext("Loading accounts…"))
            .xalign(0.0)
            .wrap(true)
            .css_classes(["dim-label"])
            .build();
        widget.append(&list);
        widget.append(&empty);
        Self {
            widget,
            list,
            empty,
            rows,
        }
    }

    pub fn weak_unavailable(&self) -> impl Fn() + 'static {
        let empty = self.empty.downgrade();
        move || {
            if let Some(empty) = empty.upgrade() {
                empty.set_label(&gettext("Accounts are unavailable."));
            }
        }
    }

    pub fn weak_updater(&self) -> impl Fn(Vec<AccountHealthData>) -> bool + 'static {
        let widget = self.widget.downgrade();
        let list = self.list.downgrade();
        let empty = self.empty.downgrade();
        let rows = self.rows.clone();
        move |snapshot| {
            let (Some(widget), Some(list), Some(empty)) =
                (widget.upgrade(), list.upgrade(), empty.upgrade())
            else {
                return false;
            };
            Self {
                widget,
                list,
                empty,
                rows: rows.clone(),
            }
            .update(snapshot);
            true
        }
    }

    fn update(&self, snapshot: Vec<AccountHealthData>) {
        let mut rows = self.rows.borrow_mut();
        let ids: std::collections::HashSet<_> =
            snapshot.iter().map(|data| data.id.as_str()).collect();
        rows.retain(|id, row| {
            if ids.contains(id.as_str()) {
                true
            } else {
                self.list.remove(&row.widget);
                false
            }
        });
        for (index, data) in snapshot.into_iter().enumerate() {
            let id = data.id.clone();
            let row = rows.entry(id.clone()).or_insert_with(|| {
                let row = AccountHealthRow::new(data.clone());
                self.list.insert(&row.widget, index as i32);
                row
            });
            row.update(data);
            if row.widget.index() != index as i32 {
                self.list.remove(&row.widget);
                self.list.insert(&row.widget, index as i32);
            }
        }
        self.empty.set_label(&gettext("No accounts are linked."));
        self.empty.set_visible(rows.is_empty());
        self.list.set_visible(!rows.is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc};

    fn account(
        id: &str,
        health: SyncHealth,
        storage: Option<StorageUsageData>,
    ) -> AccountHealthData {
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
        let list = AccountHealthList::new({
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
                list.list.emit_by_name::<()>(
                    "row-activated",
                    &[&list.list.row_at_index(index).unwrap()],
                );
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
}
