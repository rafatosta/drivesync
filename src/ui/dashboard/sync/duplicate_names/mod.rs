//! Independent duplicate-name navigation page. This component never opens an Engine or mutates files.
mod models;
use adw::{gtk, prelude::*};
use gettextrs::gettext;
pub use models::*;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

type RequestCallback = Rc<RefCell<Option<Rc<dyn Fn(RenameRequest)>>>>;
pub struct RenamePage {
    pub page: adw::NavigationPage,
    navigation: gtk::glib::WeakRef<adw::NavigationView>,
    occurrence: Rc<DuplicateOccurrence>,
    selected: Rc<RefCell<Option<String>>>,
    automatic: gtk::CheckButton,
    custom: gtk::CheckButton,
    entry: adw::EntryRow,
    preview: gtk::Box,
    feedback: gtk::Label,
    rename: gtk::Button,
    cancel: gtk::Button,
    controls: gtk::Box,
    accepted: Rc<RefCell<Option<RenamePreview>>>,
    running: Cell<bool>,
    preview_callback: RequestCallback,
    rename_callback: RequestCallback,
}
impl RenamePage {
    pub fn new(occurrence: DuplicateOccurrence, navigation: &adw::NavigationView) -> Rc<Self> {
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&adw::HeaderBar::new());
        let body = gtk::Box::new(gtk::Orientation::Vertical, 20);
        body.set_margin_top(12);
        body.set_margin_bottom(24);
        body.set_margin_start(24);
        body.set_margin_end(24);
        let icon = gtk::Image::from_icon_name("edit-copy-symbolic");
        icon.set_pixel_size(48);
        body.append(&icon);
        let title = gtk::Label::new(Some(&gettext("Files with duplicate names")));
        title.add_css_class("title-1");
        title.set_wrap(true);
        body.append(&title);
        let description = gtk::Label::new(Some(&gettext(
            "Select the file you want to rename. The other files will keep their names.",
        )));
        description.set_wrap(true);
        description.add_css_class("dim-label");
        body.append(&description);
        if let Some(folder) = &occurrence.folder {
            let label = gtk::Label::new(Some(folder));
            label.set_wrap(true);
            label.set_selectable(true);
            body.append(&label);
        }
        if !occurrence.complete {
            let notice = gtk::Label::new(Some(&gettext("Only currently identified files are shown. The full file list is not available yet.")));
            notice.set_wrap(true);
            notice.add_css_class("dim-label");
            body.append(&notice);
        }
        let controls = gtk::Box::new(gtk::Orientation::Vertical, 20);
        let files = adw::PreferencesGroup::builder()
            .title(gettext("Select file"))
            .build();
        let selected = Rc::new(RefCell::new(
            occurrence.files.first().map(|file| file.id.clone()),
        ));
        let mut choices: Vec<gtk::CheckButton> = Vec::new();
        for (index, file) in occurrence.files.iter().enumerate() {
            let choice = gtk::CheckButton::new();
            choice.set_widget_name(&format!("duplicate-rename-file-{index}"));
            if let Some(first) = choices.first() {
                choice.set_group(Some(first));
            }
            let row = adw::ActionRow::builder()
                .title(&file.name)
                .subtitle(metadata(file))
                .use_markup(false)
                .build();
            row.add_prefix(&gtk::Image::from_icon_name("text-x-generic-symbolic"));
            row.add_suffix(&choice);
            row.set_activatable_widget(Some(&choice));
            files.add(&row);
            choices.push(choice);
        }
        if let Some(first) = choices.first() {
            first.set_active(true);
        }
        controls.append(&files);
        let mode = adw::PreferencesGroup::builder()
            .title(gettext("Rename mode"))
            .build();
        let automatic = gtk::CheckButton::new();
        let custom = gtk::CheckButton::new();
        custom.set_group(Some(&automatic));
        automatic.set_active(true);
        for (button, title) in [(&automatic, "Automatic"), (&custom, "Custom")] {
            let row = adw::ActionRow::builder().title(gettext(title)).build();
            row.add_prefix(button);
            row.set_activatable_widget(Some(button));
            mode.add(&row);
        }
        mode.set_description(Some(&gettext(
            "An available numbered name, such as file (1).txt, will be suggested.",
        )));
        let entry = adw::EntryRow::builder().title(gettext("New name")).build();
        entry.set_visible(false);
        mode.add(&entry);
        controls.append(&mode);
        body.append(&controls);
        let results = adw::PreferencesGroup::builder()
            .title(gettext("Result"))
            .build();
        let preview = gtk::Box::new(gtk::Orientation::Vertical, 6);
        results.add(&preview);
        body.append(&results);
        let feedback = gtk::Label::builder().wrap(true).xalign(0.0).build();
        feedback.set_widget_name("duplicate-rename-feedback");
        body.append(&feedback);
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let cancel = gtk::Button::with_label(&gettext("Cancel"));
        cancel.set_hexpand(true);
        let rename = gtk::Button::with_label(&gettext("Rename"));
        rename.set_hexpand(true);
        rename.add_css_class("suggested-action");
        rename.set_sensitive(false);
        rename.set_widget_name("duplicate-rename-submit");
        actions.append(&cancel);
        actions.append(&rename);
        actions.set_margin_top(12);
        actions.set_margin_bottom(18);
        actions.set_margin_start(24);
        actions.set_margin_end(24);
        toolbar.add_bottom_bar(
            &adw::Clamp::builder()
                .maximum_size(600)
                .child(&actions)
                .build(),
        );
        let clamp = adw::Clamp::builder().maximum_size(600).child(&body).build();
        toolbar.set_content(Some(
            &gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .child(&clamp)
                .build(),
        ));
        let page = adw::NavigationPage::new(&toolbar, &gettext("Files with duplicate names"));
        page.set_widget_name("duplicate-name-resolution");
        let value = Rc::new(Self {
            page,
            navigation: navigation.downgrade(),
            occurrence: Rc::new(occurrence),
            selected,
            automatic,
            custom,
            entry,
            preview,
            feedback,
            rename,
            cancel,
            controls,
            accepted: Rc::default(),
            running: Cell::new(false),
            preview_callback: Rc::default(),
            rename_callback: Rc::default(),
        });
        for (choice, file) in choices.iter().zip(&value.occurrence.files) {
            choice.connect_toggled({
                let value = Rc::downgrade(&value);
                let id = file.id.clone();
                move |choice| {
                    let Some(value) = value.upgrade() else {
                        return;
                    };
                    if choice.is_active() {
                        *value.selected.borrow_mut() = Some(id.clone());
                        value.request_preview();
                    }
                }
            });
        }
        value.custom.connect_toggled({
            let value = Rc::downgrade(&value);
            move |_| {
                let Some(value) = value.upgrade() else {
                    return;
                };
                value.entry.set_visible(value.custom.is_active());
                value.request_preview();
            }
        });
        value.entry.connect_changed({
            let value = Rc::downgrade(&value);
            move |_| {
                if let Some(value) = value.upgrade() {
                    value.request_preview();
                }
            }
        });
        value.cancel.connect_clicked({
            let value = Rc::downgrade(&value);
            move |_| {
                if let Some(value) = value.upgrade() {
                    value.close();
                }
            }
        });
        value.rename.connect_clicked({
            let value = Rc::downgrade(&value);
            move |_| {
                let Some(value) = value.upgrade() else {
                    return;
                };
                if value.running.get() {
                    return;
                }
                let request = value.request();
                if let Some(request) = request.filter(|request| {
                    value
                        .accepted
                        .borrow()
                        .as_ref()
                        .is_some_and(|preview| &preview.request == request)
                }) {
                    value.set_state(RenameState::Running);
                    let callback = value.rename_callback.borrow().clone();
                    if let Some(callback) = callback {
                        callback(request);
                    } else {
                        value.set_state(RenameState::Failed(gettext(
                            "Renaming is not available yet.",
                        )));
                    }
                }
            }
        });
        // Release backend callbacks when the user leaves this page.
        value.page.connect_hidden({
            let preview = value.preview_callback.clone();
            let rename = value.rename_callback.clone();
            move |_| {
                preview.borrow_mut().take();
                rename.borrow_mut().take();
            }
        });
        value.request_preview();
        value
    }
    fn close(&self) {
        if let Some(navigation) = self.navigation.upgrade() {
            if navigation.visible_page().as_ref() == Some(&self.page) {
                navigation.pop();
            }
        }
    }
    pub fn request(&self) -> Option<RenameRequest> {
        Some(RenameRequest {
            occurrence_id: self.occurrence.id.clone(),
            file_id: self.selected.borrow().clone()?,
            mode: if self.automatic.is_active() {
                RenameMode::Automatic
            } else {
                RenameMode::Custom(self.entry.text().into())
            },
        })
    }
    #[expect(dead_code, reason = "Reserved for the duplicate-name backend")]
    pub fn connect_preview_requested(&self, callback: impl Fn(RenameRequest) + 'static) {
        *self.preview_callback.borrow_mut() = Some(Rc::new(callback));
        self.request_preview();
    }
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "Reserved for the duplicate-name backend")
    )]
    pub fn connect_rename_requested(&self, callback: impl Fn(RenameRequest) + 'static) {
        *self.rename_callback.borrow_mut() = Some(Rc::new(callback));
    }
    fn request_preview(&self) {
        if self.running.get() {
            return;
        }
        self.accepted.borrow_mut().take();
        self.rename.set_sensitive(false);
        self.draw_preview(None);
        self.feedback
            .set_label(&gettext("Name preview and renaming are not available yet."));
        if let (Some(request), Some(callback)) =
            (self.request(), self.preview_callback.borrow().clone())
        {
            self.feedback.set_label(&gettext("Preparing preview…"));
            callback(request);
        }
    }
    /// Accepts only previews for the exact current selection and mode, with every displayed file.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "Reserved for the duplicate-name backend")
    )]
    pub fn set_preview(&self, preview: RenamePreview) {
        if self.running.get()
            || self.request().as_ref() != Some(&preview.request)
            || preview.names.len() != self.occurrence.files.len()
            || self.occurrence.files.iter().any(|file| {
                preview
                    .names
                    .iter()
                    .filter(|(id, _)| id == &file.id)
                    .count()
                    != 1
            })
        {
            return;
        }
        self.draw_preview(Some(&preview));
        self.feedback.set_label("");
        self.rename.set_sensitive(true);
        *self.accepted.borrow_mut() = Some(preview);
    }
    fn draw_preview(&self, preview: Option<&RenamePreview>) {
        while let Some(child) = self.preview.first_child() {
            self.preview.remove(&child);
        }
        for file in &self.occurrence.files {
            let name = preview
                .and_then(|preview| preview.names.iter().find(|(id, _)| id == &file.id))
                .map(|(_, name)| name.as_str())
                .unwrap_or(&file.name);
            let selected = self.selected.borrow().as_ref() == Some(&file.id);
            let label = gtk::Label::builder()
                .label(format!(
                    "{name} — {}",
                    gettext(if selected && preview.is_none() {
                        "Awaiting name preview"
                    } else if selected {
                        "Will be renamed"
                    } else {
                        "Unchanged"
                    })
                ))
                .xalign(0.0)
                .wrap(true)
                .build();
            if selected {
                label.add_css_class("accent");
            }
            self.preview.append(&label);
        }
    }
    pub fn set_state(&self, state: RenameState) {
        let running = matches!(state, RenameState::Running);
        self.running.set(running);
        self.controls.set_sensitive(!running);
        self.cancel.set_sensitive(!running);
        self.page.set_can_pop(!running);
        self.rename
            .set_sensitive(!running && self.accepted.borrow().is_some());
        match state {
            RenameState::Editing => self.feedback.set_label(""),
            RenameState::Running => self.feedback.set_label(&gettext("Renaming…")),
            RenameState::Failed(message) => self.feedback.set_label(&message),
            RenameState::Succeeded => {
                self.close();
            }
        }
    }
}
fn metadata(file: &DuplicateFile) -> String {
    let size = file
        .size
        .map(|size| gtk::glib::format_size(size).to_string())
        .unwrap_or_else(|| gettext("Size unavailable"));
    let date = file
        .modified_millis
        .and_then(|millis| gtk::glib::DateTime::from_unix_utc(millis / 1000).ok())
        .and_then(|date| date.to_local().ok())
        .and_then(|date| date.format("%x %H:%M").ok())
        .map(|date| date.to_string())
        .unwrap_or_else(|| gettext("Modification date unavailable"));
    format!("{size} · {date}")
}

#[cfg(test)]
mod tests {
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
}
