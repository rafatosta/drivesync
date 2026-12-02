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
    feedback: gtk::Label,
    pub(in crate::ui::dashboard) local: gtk::Button,
    pub(in crate::ui::dashboard) remote: gtk::Button,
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
            .default_width(560)
            .default_height(540)
            .title(gettext("Synchronization conflicts"))
            .build();
        let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
        for edge in [
            gtk::PositionType::Top,
            gtk::PositionType::Bottom,
            gtk::PositionType::Left,
            gtk::PositionType::Right,
        ] {
            match edge {
                gtk::PositionType::Top => body.set_margin_top(18),
                gtk::PositionType::Bottom => body.set_margin_bottom(18),
                gtk::PositionType::Left => body.set_margin_start(18),
                _ => body.set_margin_end(18),
            }
        }
        let text = label();
        body.append(&text);
        let feedback = label();
        body.append(&feedback);
        let actions = gtk::Box::new(gtk::Orientation::Vertical, 6);
        let local = gtk::Button::with_label(&gettext("Use local version"));
        let remote = gtk::Button::with_label(&gettext("Use Drive version"));
        let confirm = gtk::Button::with_label(&gettext("Confirm choice"));
        let later = gtk::Button::with_label(&gettext("Decide later"));
        for button in [&local, &remote, &confirm, &later] {
            actions.append(button);
        }
        body.append(&actions);
        window.set_child(Some(&gtk::ScrolledWindow::builder().child(&body).build()));
        let value = Self {
            window,
            text,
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
            button.connect_clicked(move |_| {
                if *state.borrow() == ConflictResolverState::Reviewing {
                    *selected.borrow_mut() = Some(choice);
                    *state.borrow_mut() = ConflictResolverState::Confirming;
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
            move |confirm| {
                if *state.borrow() != ConflictResolverState::Confirming {
                    return;
                }
                let (Some(conflict), Some(choice)) =
                    (conflict.borrow().clone(), *selected.borrow())
                else {
                    return;
                };
                *state.borrow_mut() = ConflictResolverState::Submitting;
                confirm.set_sensitive(false);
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
                        id: conflict.id,
                        revision: conflict.revision,
                        choice,
                    });
                }
            }
        });
        value.set_state(ConflictResolverState::Loading);
        value
    }
    pub(in crate::ui::dashboard) fn set_conflict(&self, conflict: ConflictView) {
        self.text.set_label(&format!(
            "{}\n{}\n\n{}\n{}\n\n{}\n{}\n\n{}",
            conflict.name,
            conflict.differences,
            gettext("Computer"),
            conflict.local,
            gettext("Drive"),
            conflict.remote,
            gettext("File contents are preserved before replacement.")
        ));
        *self.conflict.borrow_mut() = Some(conflict);
        self.choice.borrow_mut().take();
        self.set_state(ConflictResolverState::Reviewing);
    }
    pub(in crate::ui::dashboard) fn set_state(&self, state: ConflictResolverState) {
        *self.state.borrow_mut() = state;
        self.local
            .set_sensitive(state == ConflictResolverState::Reviewing);
        self.remote
            .set_sensitive(state == ConflictResolverState::Reviewing);
        self.later.set_label(&gettext(
            if matches!(
                state,
                ConflictResolverState::Reviewing | ConflictResolverState::Confirming
            ) {
                "Decide later"
            } else {
                "Close"
            },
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
        dialog.local.emit_clicked();
        assert_eq!(dialog.state(), ConflictResolverState::Confirming);
        dialog.confirm.emit_clicked();
        dialog.confirm.emit_clicked();
        assert_eq!(choices.get(), 1);
        assert_eq!(dialog.state(), ConflictResolverState::Submitting);
        dialog.set_conflict(ConflictView {
            id: "conflict-1".into(),
            revision: 8,
            name: "Relatório".into(),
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
