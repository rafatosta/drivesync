//! Native account navigation, independent of account loading and persistence.
use adw::{gtk, prelude::*};
use drivesync_engine::{Account, AccountId};
use gettextrs::gettext;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

type MenuFactory = Rc<dyn Fn(&Account) -> gtk::MenuButton>;

#[derive(Clone)]
pub(super) struct AccountSidebar {
    pub(crate) heading: gtk::Label,
    pub(crate) list: gtk::ListBox,
    accounts: Rc<RefCell<Vec<Account>>>,
    rebuilding: Rc<Cell<bool>>,
    menu: Option<MenuFactory>,
}
#[derive(Clone)]
pub(super) struct SidebarHandle {
    heading: gtk::glib::WeakRef<gtk::Label>,
    list: gtk::glib::WeakRef<gtk::ListBox>,
    accounts: Rc<RefCell<Vec<Account>>>,
    rebuilding: Rc<Cell<bool>>,
    menu: Option<MenuFactory>,
}
impl SidebarHandle {
    pub(crate) fn upgrade(&self) -> Option<AccountSidebar> {
        Some(AccountSidebar {
            heading: self.heading.upgrade()?,
            list: self.list.upgrade()?,
            accounts: self.accounts.clone(),
            rebuilding: self.rebuilding.clone(),
            menu: self.menu.clone(),
        })
    }
}
impl AccountSidebar {
    pub(crate) fn downgrade(&self) -> SidebarHandle {
        SidebarHandle {
            heading: self.heading.downgrade(),
            list: self.list.downgrade(),
            accounts: self.accounts.clone(),
            rebuilding: self.rebuilding.clone(),
            menu: self.menu.clone(),
        }
    }
    pub(crate) fn new() -> Self {
        let heading = gtk::Label::builder()
            .label(account_count_label(0))
            .xalign(0.0)
            .css_classes(["heading"])
            .margin_top(12)
            .margin_bottom(4)
            .margin_start(12)
            .margin_end(12)
            .build();
        heading.set_widget_name("dashboard-accounts-heading");
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::Single)
            .activate_on_single_click(true)
            .css_classes(["navigation-sidebar"])
            .build();
        list.set_widget_name("dashboard-accounts");
        Self {
            heading,
            list,
            accounts: Rc::default(),
            rebuilding: Rc::default(),
            menu: None,
        }
    }
    pub(crate) fn with_menu(
        mut self,
        factory: impl Fn(&Account) -> gtk::MenuButton + 'static,
    ) -> Self {
        self.menu = Some(Rc::new(factory));
        self
    }
    pub(crate) fn selected(&self) -> Option<Account> {
        let index = self.list.selected_row()?.index() as usize;
        self.accounts.borrow().get(index).cloned()
    }
    pub(crate) fn select_id(&self, id: &str) {
        let index = self
            .accounts
            .borrow()
            .iter()
            .position(|account| account.id.0 == id);
        if let Some(index) = index {
            self.list
                .select_row(self.list.row_at_index(index as i32).as_ref());
        }
    }
    /// Replaces the snapshot while retaining selection by account identity.
    pub(crate) fn set_accounts(&self, accounts: Vec<Account>) {
        let selected: Option<AccountId> = self.selected().map(|account| account.id);
        self.rebuilding.set(true);
        while let Some(child) = self.list.first_child() {
            self.list.remove(&child);
        }
        self.heading.set_label(&account_count_label(accounts.len()));
        *self.accounts.borrow_mut() = accounts.clone();
        let mut chosen = None;
        for (index, account) in accounts.iter().enumerate() {
            let name = account
                .display_name
                .as_deref()
                .or(account.email.as_deref())
                .unwrap_or(&account.provider_user_id);
            let row = adw::ActionRow::builder()
                .title(name)
                .subtitle(account.email.as_deref().unwrap_or(""))
                .use_markup(false)
                .activatable(true)
                .build();
            row.set_title_lines(1);
            row.set_subtitle_lines(1);
            row.add_prefix(&adw::Avatar::new(32, Some(name), true));
            if let Some(menu) = &self.menu {
                row.add_suffix(&menu(account));
            }
            if selected.as_ref() == Some(&account.id) {
                chosen = Some(index);
            }
            self.list.append(&row);
        }
        self.list.select_row(
            chosen
                .and_then(|index| self.list.row_at_index(index as i32))
                .as_ref(),
        );
        self.rebuilding.set(false);
        if selected.is_some() {
            self.list
                .emit_by_name::<()>("row-selected", &[&self.list.selected_row()]);
        }
    }
    pub(crate) fn on_selected(&self, callback: impl Fn(Option<Account>) + 'static) {
        let accounts = self.accounts.clone();
        let rebuilding = self.rebuilding.clone();
        self.list.connect_row_selected(move |_, row| {
            if !rebuilding.get() {
                callback(row.and_then(|row| accounts.borrow().get(row.index() as usize).cloned()));
            }
        });
    }
}

fn account_count_label(count: usize) -> String {
    gettext("Accounts · {count}").replace("{count}", &count.to_string())
}

#[cfg(test)]
pub(super) fn exercise(account: &Account) {
    let sidebar = AccountSidebar::new();
    let mut second = account.clone();
    second.id = AccountId("sidebar-second".into());
    second.display_name = Some("Work <&>".into());
    sidebar.set_accounts(vec![account.clone(), second.clone()]);
    sidebar
        .list
        .select_row(sidebar.list.row_at_index(1).as_ref());
    assert_eq!(sidebar.selected().unwrap().id, second.id);
    sidebar.set_accounts(vec![second.clone(), account.clone()]);
    assert_eq!(sidebar.selected().unwrap().id, second.id);
    sidebar.set_accounts(vec![account.clone()]);
    assert!(sidebar.selected().is_none());
    sidebar.set_accounts(Vec::new());
    assert!(sidebar.selected().is_none());
}
