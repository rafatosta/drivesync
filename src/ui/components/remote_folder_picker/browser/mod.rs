//! Grid controller with generation-guarded asynchronous pages and known paths.
use super::{folder_item, model::*, navigation::Navigation, source::*};
use adw::{gtk, prelude::*};
use gettextrs::gettext;
use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    rc::Rc,
};
/// Widgets own the controller through signals; the controller keeps weak widgets.
pub(super) struct Browser {
    pub(crate) root: gtk::Box,
    pub(crate) selected_path: gtk::Label,
    state: Rc<State>,
}
struct State {
    source: Rc<dyn RemoteFolderSource>,
    navigation: RefCell<Navigation>,
    selected: RefCell<RemoteFolderLocation>,
    generation: Cell<u64>,
    query: RefCell<Option<gtk::glib::JoinHandle<()>>>,
    store: gtk::gio::ListStore,
    #[cfg(test)]
    selection: gtk::glib::WeakRef<gtk::SingleSelection>,
    breadcrumbs: gtk::glib::WeakRef<gtk::Box>,
    status: gtk::glib::WeakRef<gtk::Label>,
    spinner: gtk::glib::WeakRef<gtk::Spinner>,
    back: gtk::glib::WeakRef<gtk::Button>,
    forward: gtk::glib::WeakRef<gtk::Button>,
    selected_path: gtk::glib::WeakRef<gtk::Label>,
    retry: gtk::glib::WeakRef<gtk::Button>,
    feedback: gtk::glib::WeakRef<gtk::Box>,
}
impl Browser {
    pub(crate) fn location(&self) -> RemoteFolderLocation {
        self.state.selected.borrow().clone()
    }
    pub(crate) fn new(root_folder: RemoteFolder, source: Rc<dyn RemoteFolderSource>) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 12);
        root.set_vexpand(true);
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let back = gtk::Button::from_icon_name("go-previous-symbolic");
        back.set_tooltip_text(Some(&gettext("Back")));
        let forward = gtk::Button::from_icon_name("go-next-symbolic");
        forward.set_tooltip_text(Some(&gettext("Forward")));
        let refresh = gtk::Button::from_icon_name("view-refresh-symbolic");
        refresh.set_tooltip_text(Some(&gettext("Refresh")));
        let breadcrumbs = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        breadcrumbs.add_css_class("remote-path");
        let path_scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Automatic)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .hexpand(true)
            .child(&breadcrumbs)
            .build();
        bar.append(&back);
        bar.append(&forward);
        bar.append(&path_scroll);
        bar.append(&refresh);
        root.append(&bar);
        let feedback = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let spinner = gtk::Spinner::new();
        let status = gtk::Label::builder().wrap(true).xalign(0.0).build();
        let retry = gtk::Button::with_label(&gettext("Try again"));
        retry.set_visible(false);
        feedback.append(&spinner);
        feedback.append(&status);
        feedback.append(&retry);
        root.append(&feedback);
        let store = gtk::gio::ListStore::new::<gtk::glib::BoxedAnyObject>();
        let selection = gtk::SingleSelection::new(Some(store.clone()));
        selection.set_autoselect(false);
        selection.set_can_unselect(true);
        let grid = gtk::GridView::new(Some(selection.clone()), Some(folder_item::factory()));
        grid.set_min_columns(1);
        grid.set_max_columns(4);
        grid.set_single_click_activate(false);
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&grid)
            .build();
        root.append(&scroll);
        let selected_path = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .selectable(true)
            .build();
        let location = RemoteFolderLocation {
            folder: root_folder.clone(),
            path: vec![root_folder.clone()],
        };
        let mut navigation = Navigation::default();
        navigation.visit(vec![root_folder]);
        let state = Rc::new(State {
            source,
            navigation: RefCell::new(navigation),
            selected: RefCell::new(location),
            generation: Cell::new(0),
            query: RefCell::new(None),
            store,
            #[cfg(test)]
            selection: selection.downgrade(),
            breadcrumbs: breadcrumbs.downgrade(),
            status: status.downgrade(),
            spinner: spinner.downgrade(),
            back: back.downgrade(),
            forward: forward.downgrade(),
            selected_path: selected_path.downgrade(),
            retry: retry.downgrade(),
            feedback: feedback.downgrade(),
        });
        selection.connect_selected_item_notify({
            let state = state.clone();
            move |selection| {
                if let Some(item) = selection.selected_item() {
                    let item = item.downcast::<gtk::glib::BoxedAnyObject>().unwrap();
                    let folder = item.borrow::<RemoteFolder>().clone();
                    let mut path = state.navigation.borrow().path();
                    path.push(folder.clone());
                    state.select(RemoteFolderLocation { folder, path });
                }
            }
        });
        grid.connect_activate({
            let state = state.clone();
            move |_, index| {
                if let Some(item) = state.store.item(index) {
                    let item = item.downcast::<gtk::glib::BoxedAnyObject>().unwrap();
                    let mut path = state.navigation.borrow().path();
                    path.push(item.borrow::<RemoteFolder>().clone());
                    state.visit(path);
                }
            }
        });
        for (button, ahead) in [(back, false), (forward, true)] {
            button.connect_clicked({
                let state = state.clone();
                move |_| {
                    state.navigation.borrow_mut().step(ahead);
                    state.load();
                }
            });
        }
        for button in [refresh, retry] {
            button.connect_clicked({
                let state = state.clone();
                move |_| state.load()
            });
        }
        // Closing/destroying the browser invalidates all outstanding page responses.
        root.connect_unrealize({
            let state = state.clone();
            move |_| {
                state.generation.set(state.generation.get() + 1);
                if let Some(query) = state.query.borrow_mut().take() {
                    query.abort();
                }
            }
        });
        state.load();
        selected_path.set_tooltip_text(Some(&gettext(
            "Select current folder using the last breadcrumb",
        )));
        Self {
            root,
            selected_path,
            state,
        }
    }
}
mod state;

/// Exercises navigation while earlier queries are still outstanding on GTK's thread.
#[cfg(test)]
pub(super) async fn exercise_browser() {
    let mut source = super::MockFolderSource::default();
    source.delay = std::time::Duration::from_millis(10);
    source.page_size = 7;
    let root = source.root();
    let projects = source.list_folders(&root.id, None).await.unwrap().folders[1].clone();
    let drive = source
        .list_folders(&projects.id, None)
        .await
        .unwrap()
        .folders[0]
        .clone();
    let browser = Browser::new(root.clone(), Rc::new(source));
    browser
        .state
        .visit(vec![root.clone(), projects.clone(), drive]);
    gtk::glib::timeout_future(std::time::Duration::from_millis(80)).await;
    assert_eq!(browser.state.store.n_items(), 7);
    assert_eq!(browser.location().folder.name, "DriveSync");
    let first = browser
        .state
        .store
        .item(0)
        .unwrap()
        .downcast::<gtk::glib::BoxedAnyObject>()
        .unwrap();
    let first = first.borrow::<RemoteFolder>().clone();
    browser.state.selection.upgrade().unwrap().set_selected(0);
    assert_eq!(browser.location().folder, first);
    let mut path = browser.state.navigation.borrow().path();
    path.push(first);
    browser.state.visit(path);
    gtk::glib::timeout_future(std::time::Duration::from_millis(30)).await;
    assert_eq!(browser.state.store.n_items(), 0);
    assert_eq!(
        browser.state.status.upgrade().unwrap().label(),
        gettext("This folder has no subfolders.")
    );
    browser.state.navigation.borrow_mut().step(false);
    browser.state.load();
    gtk::glib::timeout_future(std::time::Duration::from_millis(30)).await;
    assert_eq!(browser.state.store.n_items(), 7);
    for (id, expected) in [("Erro de consulta", 0), ("Muitas pastas", 80)] {
        browser.state.visit(vec![
            root.clone(),
            RemoteFolder {
                id: RemoteFolderId(id.into()),
                name: id.into(),
                parent_id: Some(root.id.clone()),
            },
        ]);
        gtk::glib::timeout_future(std::time::Duration::from_millis(300)).await;
        assert_eq!(browser.state.store.n_items(), expected);
        assert_eq!(
            browser.state.retry.upgrade().unwrap().is_visible(),
            expected == 0
        );
    }
    browser.state.visit(vec![root.clone()]);
    assert_eq!(browser.location().folder, root);
}
