use super::components;
use adw::{gtk, prelude::*};
use gettextrs::gettext;
use std::{cell::RefCell, rc::Rc};
fn label() -> gtk::Label {
    gtk::Label::builder()
        .wrap(true)
        .xalign(0.0)
        .selectable(false)
        .build()
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::ui::dashboard) struct ConflictView {
    pub(in crate::ui::dashboard) id: String,
    pub(in crate::ui::dashboard) revision: u64,
    pub(in crate::ui::dashboard) name: String,
    pub(in crate::ui::dashboard) account: String,
    pub(in crate::ui::dashboard) local: String,
    pub(in crate::ui::dashboard) remote: String,
    pub(in crate::ui::dashboard) differences: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui::dashboard) enum ConflictResolverState {
    Loading,
    Reviewing,
    Confirming,
    Submitting,
    Applying,
    Resolved,
    Stale,
    Failed,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui::dashboard) enum ConflictChoice {
    KeepLocal,
    KeepRemote,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::ui::dashboard) struct ConflictChoiceRequest {
    pub(in crate::ui::dashboard) id: String,
    pub(in crate::ui::dashboard) revision: u64,
    pub(in crate::ui::dashboard) choice: ConflictChoice,
}
type ChoiceCallback = Rc<RefCell<Option<Box<dyn Fn(ConflictChoiceRequest)>>>>;
#[derive(Clone)]
/// Revision-bound, explicitly confirmed choice; submission never implies resolution.
pub(in crate::ui::dashboard) struct ConflictResolver {
    pub(in crate::ui::dashboard) window: gtk::Window,
    text: gtk::Label,
    icon: gtk::Image,
    details: gtk::Label,
    local_metadata: gtk::Label,
    remote_metadata: gtk::Label,
    result: gtk::Label,
    feedback: gtk::Label,
    pub(in crate::ui::dashboard) local: gtk::CheckButton,
    pub(in crate::ui::dashboard) remote: gtk::CheckButton,
    pub(in crate::ui::dashboard) confirm: gtk::Button,
    pub(in crate::ui::dashboard) later: gtk::Button,
    conflict: Rc<RefCell<Option<ConflictView>>>,
    state: Rc<RefCell<ConflictResolverState>>,
    choice: Rc<RefCell<Option<ConflictChoice>>>,
    callback: ChoiceCallback,
}
impl ConflictResolver {
    pub(in crate::ui::dashboard) fn new() -> Self {
        let window = gtk::Window::builder()
            .modal(true)
            .default_width(960)
            .default_height(760)
            .title(gettext("Synchronization conflicts"))
            .build();
        let toolbar = adw::ToolbarView::new();
        let body = gtk::Box::new(gtk::Orientation::Vertical, 16);
        body.set_margin_top(24);
        body.set_margin_bottom(24);
        body.set_margin_start(24);
        body.set_margin_end(24);
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 24);
        let icon = gtk::Image::from_icon_name("text-x-generic-symbolic");
        icon.set_pixel_size(96);
        let titles = gtk::Box::new(gtk::Orientation::Vertical, 6);
        let text = components::text("");
        text.add_css_class("title-1");
        let details = components::text("");
        details.add_css_class("dim-label");
        titles.append(&text);
        titles.append(&details);
        header.append(&icon);
        header.append(&titles);
        body.append(&header);
        body.append(&components::notice());
        let comparison = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .min_children_per_line(1)
            .max_children_per_line(2)
            .column_spacing(12)
            .row_spacing(12)
            .homogeneous(true)
            .build();
        let (local_card, local_metadata) =
            components::version(&gettext("On this computer"), "computer-symbolic");
        let (remote_card, remote_metadata) =
            components::version(&gettext("Google Drive"), "folder-remote-symbolic");
        for card in [&local_card, &remote_card] {
            card.set_size_request(320, -1);
            comparison.insert(card, -1);
        }
        body.append(&comparison);
        let options = adw::PreferencesGroup::builder()
            .title(gettext("How would you like to resolve this conflict?"))
            .build();
        let (both_row, both) = components::option(&gettext("Keep both versions"), &gettext("Synchronizing both versions as separate files is not available yet. Recovery copies are preserved with either choice below."), None);
        both_row.set_sensitive(false);
        let (local_row, local) = components::option(
            &gettext("Keep the version on this computer"),
            &gettext("Replace the Google Drive version after preserving recovery copies."),
            Some(&both),
        );
        let (remote_row, remote) = components::option(
            &gettext("Keep the Google Drive version"),
            &gettext("Replace the version on this computer after preserving recovery copies."),
            Some(&local),
        );
        for row in [&both_row, &local_row, &remote_row] {
            options.add(row);
        }
        body.append(&options);
        let preview = components::card();
        let preview_body = components::content(&preview);
        preview_body.append(&components::heading(&gettext("Expected result")));
        let result = components::text(&gettext("Select a version to see the expected result."));
        preview_body.append(&result);
        body.append(&preview);
        let feedback = label();
        body.append(&feedback);
        let clamp = adw::Clamp::builder()
            .maximum_size(1080)
            .child(&body)
            .build();
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&clamp)
            .build();
        toolbar.set_content(Some(&scroll));
        let actions = gtk::ActionBar::new();
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let confirm = gtk::Button::with_label(&gettext("Resolve conflict"));
        confirm.add_css_class("suggested-action");
        let later = gtk::Button::with_label(&gettext("Cancel"));
        buttons.append(&later);
        buttons.append(&confirm);
        actions.pack_end(&buttons);
        toolbar.add_bottom_bar(&actions);
        window.set_child(Some(&toolbar));
        let value = Self {
            window,
            text,
            icon,
            details,
            local_metadata,
            remote_metadata,
            result,
            feedback,
            local,
            remote,
            confirm,
            later,
            conflict: Rc::default(),
            state: Rc::new(RefCell::new(ConflictResolverState::Loading)),
            choice: Rc::default(),
            callback: Rc::default(),
        };
        for (button, choice) in [
            (&value.local, ConflictChoice::KeepLocal),
            (&value.remote, ConflictChoice::KeepRemote),
        ] {
            let state = value.state.clone();
            let selected = value.choice.clone();
            let confirm = value.confirm.downgrade();
            let feedback = value.feedback.downgrade();
            let result = value.result.downgrade();
            button.connect_toggled(move |button| {
                if button.is_active() && matches!(*state.borrow(), ConflictResolverState::Reviewing | ConflictResolverState::Confirming) {
                    *selected.borrow_mut() = Some(choice);
                    *state.borrow_mut() = ConflictResolverState::Confirming;
                    if let Some(result) = result.upgrade() {
                        result.set_label(&gettext(match choice {
                            ConflictChoice::KeepLocal => "The version on this computer will be synchronized to Google Drive. Original contents will be preserved in recovery copies before replacement.",
                            ConflictChoice::KeepRemote => "The Google Drive version will be synchronized to this computer. Original contents will be preserved in recovery copies before replacement.",
                        }));
                        result.add_css_class("warning");
                    }
                    if let Some(confirm) = confirm.upgrade() {
                        confirm.set_sensitive(true);
                    }
                    if let Some(feedback) = feedback.upgrade() {
                        feedback.set_label(&ConflictResolver::state_text(
                            ConflictResolverState::Confirming,
                        ));
                    }
                }
            });
        }
        value.confirm.connect_clicked({
            let state = value.state.clone();
            let selected = value.choice.clone();
            let conflict = value.conflict.clone();
            let callback = value.callback.clone();
            let local = value.local.downgrade();
            let remote = value.remote.downgrade();
            let feedback = value.feedback.downgrade();
            let later = value.later.downgrade();
            move |confirm| {
                if *state.borrow() != ConflictResolverState::Confirming {
                    return;
                }
                let (Some(snapshot), Some(choice)) =
                    (conflict.borrow().clone(), *selected.borrow())
                else {
                    return;
                };
                let parent = confirm.root().and_downcast::<gtk::Window>();
                let dialog = adw::MessageDialog::new(parent.as_ref(), Some(&gettext("Replace the other version?")), Some(&gettext("The selected version will replace the other copy during synchronization. Original contents will be preserved in recovery copies.")));
                dialog.set_widget_name("conflict-replace-confirmation");
                dialog.add_responses(&[("cancel", &gettext("Cancel")), ("replace", &gettext("Replace"))]);
                dialog.set_default_response(Some("cancel"));
                dialog.set_close_response("cancel");
                dialog.set_response_appearance("replace", adw::ResponseAppearance::Destructive);
                let state = state.clone();
                let selected = selected.clone();
                let current = snapshot;
                let conflict = conflict.clone();
                let current_revision = current.revision;
                let current_id = current.id.clone();
                let callback = callback.clone();
                let local = local.clone();
                let remote = remote.clone();
                let feedback = feedback.clone();
                let later = later.clone();
                let confirm = confirm.downgrade();
                dialog.connect_response(None, move |_, response| {
                    let stale = conflict.borrow().as_ref().is_none_or(|value| {
                        value.id != current_id || value.revision != current_revision
                    });
                    if stale || response != "replace"
                        || *state.borrow() != ConflictResolverState::Confirming
                        || *selected.borrow() != Some(choice)
                    {
                        return;
                    }
                    *state.borrow_mut() = ConflictResolverState::Submitting;
                    if let Some(confirm) = confirm.upgrade() {
                        confirm.set_sensitive(false);
                    }
                    if let Some(later) = later.upgrade() {
                        later.set_sensitive(false);
                    }
                    for button in [local.upgrade(), remote.upgrade()].into_iter().flatten() {
                        button.set_sensitive(false);
                    }
                    if let Some(feedback) = feedback.upgrade() {
                        feedback.set_label(&ConflictResolver::state_text(
                            ConflictResolverState::Submitting,
                        ));
                    }
                    if let Some(callback) = callback.borrow().as_ref() {
                        callback(ConflictChoiceRequest {
                            id: current_id.clone(),
                            revision: current_revision,
                            choice,
                        });
                    }
                });
                dialog.present();
            }
        });
        value.set_state(ConflictResolverState::Loading);
        value
    }
    pub(in crate::ui::dashboard) fn set_conflict(&self, conflict: ConflictView) {
        let path = std::path::Path::new(&conflict.name);
        let name = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy();
        self.text.set_label(&name);
        let (content_type, _) = gtk::gio::content_type_guess(Some(path), None);
        self.icon
            .set_from_gicon(&gtk::gio::content_type_get_icon(&content_type));
        self.details.set_label(&format!(
            "{}\n{}\n{}",
            conflict.differences, conflict.name, conflict.account
        ));
        self.local_metadata
            .set_label(&format!("{}\n{}", name, conflict.local));
        self.remote_metadata
            .set_label(&format!("{}\n{}", name, conflict.remote));
        self.local.set_active(false);
        self.remote.set_active(false);
        self.result
            .set_label(&gettext("Select a version to see the expected result."));
        self.result.remove_css_class("warning");
        *self.conflict.borrow_mut() = Some(conflict);
        self.choice.borrow_mut().take();
        self.set_state(ConflictResolverState::Reviewing);
    }
    pub(in crate::ui::dashboard) fn set_state(&self, state: ConflictResolverState) {
        *self.state.borrow_mut() = state;
        self.local.set_sensitive(matches!(
            state,
            ConflictResolverState::Reviewing | ConflictResolverState::Confirming
        ));
        self.remote.set_sensitive(matches!(
            state,
            ConflictResolverState::Reviewing | ConflictResolverState::Confirming
        ));
        self.later.set_label(&gettext(
            if matches!(
                state,
                ConflictResolverState::Reviewing | ConflictResolverState::Confirming
            ) {
                "Cancel"
            } else {
                "Close"
            },
        ));
        self.later.set_sensitive(!matches!(
            state,
            ConflictResolverState::Submitting | ConflictResolverState::Applying
        ));
        self.confirm
            .set_sensitive(state == ConflictResolverState::Confirming);
        self.feedback.set_label(&Self::state_text(state));
    }
    pub(in crate::ui::dashboard) fn state_text(state: ConflictResolverState) -> String {
        gettext(match state {
            ConflictResolverState::Loading => "Loading conflicts…",
            ConflictResolverState::Reviewing => "Review versions",
            ConflictResolverState::Confirming => "Confirm choice",
            ConflictResolverState::Submitting => "Submitting choice…",
            ConflictResolverState::Applying => {
                "Choice recorded. Synchronization will recheck both copies."
            }
            ConflictResolverState::Resolved => "No unresolved conflicts.",
            ConflictResolverState::Stale => {
                "The file changed. Reopen conflicts to review its current versions."
            }
            ConflictResolverState::Failed => "Operation failed",
        })
    }
    #[cfg(test)]
    pub(in crate::ui::dashboard) fn state(&self) -> ConflictResolverState {
        *self.state.borrow()
    }
    pub(in crate::ui::dashboard) fn connect_choice(
        &self,
        callback: impl Fn(ConflictChoiceRequest) + 'static,
    ) {
        *self.callback.borrow_mut() = Some(Box::new(callback));
    }
    pub(in crate::ui::dashboard) fn connect_dismissed(&self, callback: impl Fn() + 'static) {
        self.window.connect_close_request(move |_| {
            callback();
            gtk::glib::Propagation::Proceed
        });
        let window = self.window.downgrade();
        self.later.connect_clicked(move |_| {
            if let Some(window) = window.upgrade() {
                window.close();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "Requires an isolated GTK display"]
    fn conflict_choice_requires_confirmation_for_each_revision() {
        adw::init().unwrap();
        let dialog = ConflictResolver::new();
        dialog.set_conflict(ConflictView {
            id: "conflict-1".into(),
            revision: 7,
            name: "Relatório".into(),
            account: "test@example.com".into(),
            local: "Metadados indisponíveis".into(),
            remote: "Metadados indisponíveis".into(),
            differences: "Conteúdo".into(),
        });
        let choices = std::rc::Rc::new(std::cell::Cell::new(0));
        dialog.connect_choice({
            let choices = choices.clone();
            move |request| {
                assert_eq!(request.revision, 7);
                choices.set(choices.get() + 1);
            }
        });
        dialog.window.present();
        dialog.remote.set_active(true);
        dialog.local.set_active(true);
        assert!(!dialog.remote.is_active());
        assert!(dialog.result.has_css_class("warning"));
        dialog.confirm.emit_clicked();
        let cancelled = gtk::Window::list_toplevels()
            .into_iter()
            .find_map(|window| window.downcast::<adw::MessageDialog>().ok())
            .unwrap();
        cancelled.response("cancel");
        assert_eq!(
            choices.get(),
            0,
            "cancelling confirmation must not submit a choice"
        );
        assert!(dialog.confirm.is_sensitive());
        dialog.window.set_default_size(640, 760);
        gtk::glib::MainContext::default().block_on(gtk::glib::timeout_future(
            std::time::Duration::from_millis(200),
        ));
        let local_card = dialog
            .local_metadata
            .ancestor(gtk::FlowBoxChild::static_type())
            .unwrap();
        let remote_card = dialog
            .remote_metadata
            .ancestor(gtk::FlowBoxChild::static_type())
            .unwrap();
        assert!(
            remote_card.compute_bounds(&dialog.window).unwrap().y()
                > local_card.compute_bounds(&dialog.window).unwrap().y(),
            "narrow layouts must stack version cards"
        );
        dialog.window.set_default_size(960, 760);
        if let Ok(dir) = std::env::var("DRIVESYNC_UI_PREVIEW_DIR") {
            gtk::glib::MainContext::default().block_on(gtk::glib::timeout_future(
                std::time::Duration::from_millis(300),
            ));
            let child = dialog.window.child().unwrap();
            let snapshot = gtk::Snapshot::new();
            let shade = if adw::StyleManager::default().is_dark() {
                0.14
            } else {
                0.98
            };
            snapshot.append_color(
                &gtk::gdk::RGBA::new(shade, shade, shade, 1.0),
                &gtk::graphene::Rect::new(
                    0.0,
                    0.0,
                    dialog.window.width() as f32,
                    dialog.window.height() as f32,
                ),
            );
            dialog.window.snapshot_child(&child, &snapshot);
            let node = snapshot.to_node().unwrap();
            dialog
                .window
                .renderer()
                .unwrap()
                .render_texture(node, None)
                .save_to_png(format!("{dir}/conflict-review.png"))
                .unwrap();
        }
        dialog.local.set_active(true);
        assert_eq!(dialog.state(), ConflictResolverState::Confirming);
        dialog.confirm.emit_clicked();
        let confirmation = gtk::Window::list_toplevels()
            .into_iter()
            .find_map(|window| window.downcast::<adw::MessageDialog>().ok())
            .unwrap();
        confirmation.response("replace");
        dialog.confirm.emit_clicked();
        assert_eq!(choices.get(), 1);
        assert_eq!(dialog.state(), ConflictResolverState::Submitting);
        assert!(!dialog.later.is_sensitive());
        dialog.set_conflict(ConflictView {
            id: "conflict-1".into(),
            revision: 8,
            name: "Relatório".into(),
            account: "test@example.com".into(),
            local: "Versão atualizada".into(),
            remote: "Sem metadados".into(),
            differences: "Conteúdo".into(),
        });
        dialog.confirm.emit_clicked();
        assert_eq!(
            choices.get(),
            1,
            "a new revision requires another explicit review and confirmation"
        );

        for state in [
            ConflictResolverState::Applying,
            ConflictResolverState::Stale,
            ConflictResolverState::Failed,
            ConflictResolverState::Resolved,
        ] {
            dialog.set_state(state);
            assert_eq!(dialog.state(), state);
        }
        dialog.window.close();
    }
}
