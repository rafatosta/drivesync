//! Account-scoped synchronization problems and revision-bound content-conflict review.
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
    let mut descriptions = Vec::new();
    if let Some(status) =
        status.filter(|s| s.state != drivesync_engine::SynchronizationState::Stopped)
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
            let title = if duplicate_names::is_duplicate(issue.kind) {
                gettext("Duplicate names need attention")
            } else {
                match issue.kind {
                    I::Unsupported(_) => gettext("Item could not be synchronized"),
                    I::TrashRefused => gettext("Move to trash refused"),
                    I::RecoveryRequired => gettext("Interrupted operation needs verification"),
                    I::TrashRecoveryRequired => gettext("Trash recovery needs verification"),
                    _ => gettext("Synchronization needs attention"),
                }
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
    for failure in engine.synchronization_failure_details(&account.id) {
        let row = failure_row(&failure);
        descriptions.push(row.subtitle().unwrap_or_default().into());
        problems.add(&row);
    }
    if descriptions.is_empty() && view.state.attention.has_problem() {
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
        descriptions.is_empty(),
    );
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&content));
    let page = adw::NavigationPage::new(&toolbar, &gettext("Synchronization problems"));
    page.set_widget_name("synchronization-diagnostic");
    navigation.push(&page);
}

fn is_problem(kind: SynchronizationIssueKind) -> bool {
    !matches!(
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

fn failure_row(failure: &drivesync_engine::SynchronizationFailureDetail) -> adw::ActionRow {
    let name = failure
        .item
        .local_path
        .as_ref()
        .map(|path| path.to_string_lossy().into_owned())
        .or_else(|| failure.item.display_name.clone())
        .unwrap_or_else(|| gettext("Unidentified item"));
    adw::ActionRow::builder()
        .title(gettext("Recent synchronization failure: {name}").replace("{name}", &name))
        .subtitle(format!("{}: {}", failure.code, failure.message))
        .use_markup(false)
        .build()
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
    #[test]
    #[ignore = "Requires an isolated GTK display"]
    fn synchronization_failure_row_exposes_errno_and_literal_item() {
        adw::init().unwrap();
        let row = failure_row(&drivesync_engine::SynchronizationFailureDetail {
            item: drivesync_engine::SynchronizationItem {
                local_path: Some("folder/<literal>&.txt".into()),
                item_id: None,
                remote_id: None,
                display_name: None,
            },
            code: "Unavailable".into(),
            message: "openat(O_TMPFILE): Operation not supported (os error 95)".into(),
        });
        assert!(row.title().contains("folder/<literal>&.txt"));
        assert!(row.subtitle().unwrap().contains("openat(O_TMPFILE)"));
        assert!(row.subtitle().unwrap().contains("os error 95"));
        assert!(!row.uses_markup());
    }
}
