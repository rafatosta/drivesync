//! Account-scoped synchronization problems and revision-bound conflict review.
use super::{conflicts, duplicate_names};
use adw::{gtk, prelude::*};
use drivesync_engine::{Account, Engine, SynchronizationIssueKind};
use gettextrs::gettext;

pub(in crate::ui::dashboard) fn show(
    navigation: &adw::NavigationView,
    engine: &Engine,
    account: &Account,
    state: (
        &drivesync_engine::sync_view::AccountView,
        Option<&drivesync_engine::SynchronizationStatus>,
    ),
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
    if let Some(status) = status
        .filter(|status| {
            !has_duplicates
                || !status
                    .issue
                    .as_ref()
                    .is_some_and(|issue| duplicate_names::is_duplicate(issue.kind))
        })
        .filter(|s| s.state != drivesync_engine::SynchronizationState::Stopped)
    {
        if let Some(issue) = status.issue.as_ref().filter(|issue| {
            issue.kind != SynchronizationIssueKind::Conflict
                && (status.state == drivesync_engine::SynchronizationState::Failed
                    || !matches!(
                        issue.kind,
                        SynchronizationIssueKind::Deferred
                            | SynchronizationIssueKind::DeferredFor(_)
                            | SynchronizationIssueKind::PreconditionFailed
                    ))
        }) {
            use SynchronizationIssueKind as I;
            let title = match issue.kind {
                I::Unsupported(_) => gettext("Item could not be synchronized"),
                I::TrashRefused => gettext("Move to trash refused"),
                I::RecoveryRequired => gettext("Interrupted operation needs verification"),
                I::TrashRecoveryRequired => gettext("Trash recovery needs verification"),
                _ => gettext("Synchronization needs attention"),
            };
            let description =
                crate::ui::dashboard::presentation::synchronization::description(status);
            let row = adw::ActionRow::builder()
                .title(title)
                .subtitle(&description)
                .use_markup(false)
                .build();
            if let Some(item) = &status.current_item {
                let path = item
                    .local_path
                    .as_ref()
                    .filter(|path| !path.as_os_str().is_empty());
                if let Some(name) = status
                    .current_operation
                    .as_ref()
                    .and_then(|op| op.display_name.clone())
                    .or_else(|| {
                        path.and_then(|p| p.file_name())
                            .map(|n| n.to_string_lossy().into_owned())
                    })
                    .or_else(|| item.display_name.clone())
                {
                    row.set_title(&name);
                    row.set_tooltip_text(path.map(|p| p.to_string_lossy()).as_deref());
                }
            }
            descriptions.push(description);
            problems.add(&row);
        }
    }
    if let Some(root) = &view.root {
        for pending in root
            .pending
            .iter()
            .filter(|pending| is_problem(pending.issue.kind))
        {
            let description = pending_description(pending);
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
    if descriptions.is_empty() && !has_duplicates && view.state.attention.has_problem() {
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
    group.set_visible(false);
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

fn pending_description(pending: &drivesync_engine::SynchronizationPending) -> String {
    use drivesync_engine::{
        SynchronizationAttribute as Attribute, SynchronizationVerificationSource as Source,
    };
    let name = pending
        .item
        .local_path
        .as_ref()
        .map(|p| p.to_string_lossy().into_owned())
        .or_else(|| pending.item.display_name.clone())
        .unwrap_or_else(|| gettext("Unidentified item"));
    let mut description = gettext("Pending verification: {name}").replace("{name}", &name);
    description.push('\n');
    description.push_str(
        &crate::ui::dashboard::presentation::synchronization::issue_description(
            &pending.issue,
            false,
            None,
        ),
    );
    if !pending.missing.is_empty() {
        let missing = pending
            .missing
            .iter()
            .map(|e| {
                let attribute = gettext(match e.attribute {
                    Attribute::Existence => "Presence",
                    Attribute::Kind => "Item type",
                    Attribute::Content => "Content",
                    Attribute::Name => "Name",
                    Attribute::Parent => "Parent folder",
                    Attribute::Trashed => "Trash state",
                });
                let source = gettext(match e.source {
                    Source::Local => "Computer",
                    Source::Remote => "Drive",
                    Source::Both => "Computer and Drive",
                    Source::Unspecified => "Unknown source",
                });
                format!("{attribute} ({source})")
            })
            .collect::<Vec<_>>()
            .join(", ");
        description.push('\n');
        description.push_str(&gettext("Still missing: {evidence}").replace("{evidence}", &missing));
    }
    description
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
