use super::*;

impl State {
    pub(super) fn select(&self, location: RemoteFolderLocation) {
        if let Some(label) = self.selected_path.upgrade() {
            let last = location.path.len().saturating_sub(1);
            let path = location
                .path
                .iter()
                .enumerate()
                .map(|(index, folder)| {
                    let name = gtk::glib::markup_escape_text(&folder.name);
                    if index == last {
                        format!("<b>{name}</b>")
                    } else {
                        name.to_string()
                    }
                })
                .collect::<Vec<_>>()
                .join(" / ");
            label.set_markup(&path);
        }
        *self.selected.borrow_mut() = location;
    }
    pub(super) fn visit(self: &Rc<Self>, path: Vec<RemoteFolder>) {
        self.navigation.borrow_mut().visit(path);
        self.load();
    }
    pub(super) fn load(self: &Rc<Self>) {
        if let Some(query) = self.query.borrow_mut().take() {
            query.abort();
        }
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        self.store.remove_all();
        let path = self.navigation.borrow().path();
        self.select(RemoteFolderLocation {
            folder: path.last().unwrap().clone(),
            path: path.clone(),
        });
        if let Some(bar) = self.breadcrumbs.upgrade() {
            while let Some(child) = bar.first_child() {
                bar.remove(&child);
            }
            for (index, folder) in path.iter().enumerate() {
                if index > 0 {
                    bar.append(&gtk::Image::from_icon_name("go-next-symbolic"));
                }
                let button = gtk::Button::with_label(&folder.name);
                button.add_css_class("flat");
                if index + 1 == path.len() {
                    button.add_css_class("heading");
                }
                button.connect_clicked({
                    let state = Rc::downgrade(self);
                    let path = path[..=index].to_vec();
                    move |_| {
                        if let Some(state) = state.upgrade() {
                            state.visit(path.clone());
                        }
                    }
                });
                bar.append(&button);
            }
        }
        let nav = self.navigation.borrow();
        if let Some(button) = self.back.upgrade() {
            button.set_sensitive(nav.cursor > 0);
        }
        if let Some(button) = self.forward.upgrade() {
            button.set_sensitive(nav.cursor + 1 < nav.history.len());
        }
        drop(nav);
        if let Some(feedback) = self.feedback.upgrade() {
            feedback.set_visible(true);
        }
        if let Some(spinner) = self.spinner.upgrade() {
            spinner.set_visible(true);
            spinner.start();
        }
        if let Some(status) = self.status.upgrade() {
            status.set_label(&gettext("Loading folders…"));
        }
        if let Some(retry) = self.retry.upgrade() {
            retry.set_visible(false);
        }
        let weak = Rc::downgrade(self);
        let source = self.source.clone();
        let parent = path.last().unwrap().id.clone();
        let query = gtk::glib::spawn_future_local(async move {
            let mut token: Option<String> = None;
            let mut seen = HashSet::new();
            let mut tokens = HashSet::new();
            loop {
                let result = source.list_folders(&parent, token.as_deref()).await;
                let Some(state) = weak.upgrade() else {
                    return;
                };
                if state.generation.get() != generation {
                    return;
                }
                match result {
                    Ok(page) => {
                        for folder in page.folders {
                            if folder.parent_id.as_ref() == Some(&parent)
                                && seen.insert(folder.id.clone())
                            {
                                state.store.append(&gtk::glib::BoxedAnyObject::new(folder));
                            }
                        }
                        if let Some(next) = page.next_page_token {
                            if tokens.insert(next.clone()) {
                                token = Some(next);
                                drop(state);
                                gtk::glib::timeout_future(std::time::Duration::from_millis(1))
                                    .await;
                                continue;
                            }
                            state.finish(Some(FolderSourceError::Other(gettext(
                                "Repeated page token",
                            ))));
                            return;
                        }
                        state.finish(None);
                        return;
                    }
                    Err(error) => {
                        state.finish(Some(error));
                        return;
                    }
                }
            }
        });
        *self.query.borrow_mut() = Some(query);
    }
    pub(super) fn finish(&self, error: Option<FolderSourceError>) {
        if let Some(feedback) = self.feedback.upgrade() {
            feedback.set_visible(error.is_some() || self.store.n_items() == 0);
        }
        if let Some(spinner) = self.spinner.upgrade() {
            spinner.stop();
            spinner.set_visible(false);
        }
        if let Some(retry) = self.retry.upgrade() {
            retry.set_visible(error.is_some());
        }
        if let Some(status) = self.status.upgrade() {
            status.set_label(&match error {
                Some(FolderSourceError::Unauthorized) => gettext(
                    "Access is not authorized. Close this dialog and reconnect your account.",
                ),
                Some(FolderSourceError::NotFound) => gettext("Folder not found."),
                Some(FolderSourceError::Other(message)) => message,
                Some(_) => gettext("Unable to load folders. Try again."),
                None if self.store.n_items() == 0 => gettext("This folder has no subfolders."),
                None => String::new(),
            });
        }
    }
}
