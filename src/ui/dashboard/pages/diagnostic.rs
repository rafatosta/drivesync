//! Account-scoped synchronization problems and revision-bound conflict review.
use super::{conflicts, duplicate_names};
use crate::ui::dashboard::sync::{
    backend::{map_status, pending_view},
    models::AttentionAction,
};
use adw::{gtk, prelude::*};
use drivesync_engine::{Account, Engine, SynchronizationIssueKind};
use gettextrs::gettext;
use std::{cell::RefCell, rc::Rc};

pub(super) fn show(
    navigation: &adw::NavigationView,
    engine: &Engine,
    account: &Account,
    state: (
        &drivesync_engine::sync_view::AccountView,
        Option<&drivesync_engine::SynchronizationStatus>,
    ),
    dialogs: &Rc<RefCell<Vec<gtk::Window>>>,
) {
    if navigation
        .visible_page()
        .is_some_and(|page| page.widget_name() == "synchronization-diagnostic")
    {
        return;
    }
    let (view, status) = state;
    let content = adw::PreferencesPage::new();
    let problems = adw::PreferencesGroup::builder()
        .title(gettext("Problems found"))
        .build();
    let occurrences = duplicate_names::occurrences(
        view.root
            .as_ref()
            .map_or(&[], |root| root.pending.as_slice()),
    );
    let has_duplicates = !occurrences.is_empty();
    if has_duplicates {
        content.add(&duplicate_names::build(occurrences, navigation));
    }
    let mut descriptions = Vec::new();
    if let Some(snapshot) = status
        .filter(|status| {
            !has_duplicates
                || !status
                    .issue
                    .as_ref()
                    .is_some_and(|issue| duplicate_names::is_duplicate(issue.kind))
        })
        .map(|s| map_status(s, false))
    {
        for issue in snapshot
            .attention
            .into_iter()
            .filter(|issue| issue.action != AttentionAction::OpenConflictList)
        {
            let row = adw::ActionRow::builder()
                .title(issue.title)
                .subtitle(&issue.summary)
                .use_markup(false)
                .build();
            if let Some(item) = &snapshot.item {
                row.set_title(&item.name);
                row.set_tooltip_text(item.path.as_deref());
            }
            descriptions.push(issue.summary);
            problems.add(&row);
        }
    }
    if let Some(root) = &view.root {
        for pending in root
            .pending
            .iter()
            .filter(|pending| is_problem(pending.issue.kind))
        {
            let description = pending_view(pending, None).description;
            if descriptions.contains(&description) {
                continue;
            }
            let row = adw::ActionRow::builder()
                .title(gettext("Synchronization needs attention"))
                .subtitle(&description)
                .use_markup(false)
                .build();
            problems.add(&row);
            descriptions.push(description);
        }
    }
    if descriptions.is_empty()
        && !has_duplicates
        && (view.state.attention.failures > 0 || view.state.attention.intervention)
    {
        problems.add(
            &adw::ActionRow::builder()
                .title(gettext("Synchronization needs attention"))
                .subtitle(gettext(
                    "Problem details are unavailable. Reopen this page to try again.",
                ))
                .use_markup(false)
                .build(),
        );
        descriptions.push(String::new());
    }
    if !descriptions.is_empty() {
        content.add(&problems);
    }
    let group = adw::PreferencesGroup::builder()
        .title(gettext("Synchronization conflicts"))
        .build();
    let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
    let feedback = gtk::Label::builder()
        .label(gettext("Loading conflicts…"))
        .wrap(true)
        .xalign(0.0)
        .build();
    body.append(&feedback);
    group.add(&body);
    content.add(&group);
    conflicts::populate(
        &body,
        &feedback,
        engine.clone(),
        account.clone(),
        Some(navigation.clone()),
        descriptions.is_empty() && !has_duplicates,
    );
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&content));
    let page = adw::NavigationPage::new(&toolbar, &gettext("Synchronization problems"));
    page.set_widget_name("synchronization-diagnostic");
    page.connect_hidden({
        let dialogs = dialogs.clone();
        move |_| {
            for dialog in dialogs.borrow_mut().drain(..) {
                dialog.close();
            }
        }
    });
    navigation.push(&page);
}

fn is_problem(kind: SynchronizationIssueKind) -> bool {
    !duplicate_names::is_duplicate(kind)
        && !matches!(
            kind,
            SynchronizationIssueKind::Deferred
                | SynchronizationIssueKind::DeferredFor(_)
                | SynchronizationIssueKind::PreconditionFailed
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verification_waits_are_not_problems() {
        use drivesync_engine::{SynchronizationVerificationSource, SynchronizationWait};
        assert!(!is_problem(SynchronizationIssueKind::DeferredFor(
            SynchronizationWait::ItemVerification {
                source: SynchronizationVerificationSource::Remote,
                confirmed_action: None,
            }
        )));
        assert!(!is_problem(SynchronizationIssueKind::PreconditionFailed));
        assert!(is_problem(SynchronizationIssueKind::OperationFailed));
    }
}
