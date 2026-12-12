//! Real conflict review. Buttons submit revision-bound Engine choices, never simulated outcomes.
mod components;
mod resolver;
use adw::{gtk, prelude::*};
use drivesync_engine::{
    conflicts::{
        ConflictChoice, ConflictError, ConflictResolutionStatus, ConflictVersion,
        ResolveConflictRequest,
    },
    Account, Engine,
};
use gettextrs::gettext;
use resolver::{
    ConflictChoice as ViewChoice, ConflictResolver, ConflictResolverState, ConflictView,
};
#[cfg(test)]
pub(in crate::ui::dashboard) fn present(
    parent: &impl IsA<gtk::Widget>,
    engine: Engine,
    account: Account,
) -> gtk::Window {
    let window = gtk::Window::builder()
        .title(format!(
            "{} — {}",
            gettext("Synchronization conflicts"),
            account.email.as_deref().unwrap_or("DriveSync")
        ))
        .default_width(560)
        .default_height(420)
        .modal(true)
        .build();
    if let Some(parent) = parent.root().and_downcast::<gtk::Window>() {
        window.set_transient_for(Some(&parent));
    }
    let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
    body.set_margin_top(18);
    body.set_margin_bottom(18);
    body.set_margin_start(18);
    body.set_margin_end(18);
    let feedback = gtk::Label::builder()
        .label(gettext("Loading conflicts…"))
        .wrap(true)
        .build();
    body.append(&feedback);
    window.set_child(Some(&gtk::ScrolledWindow::builder().child(&body).build()));
    window.present();
    populate(&body, &feedback, engine, account, None, false);
    window
}

pub(in crate::ui::dashboard) fn populate(
    body: &gtk::Box,
    feedback: &gtk::Label,
    engine: Engine,
    account: Account,
    navigation: Option<adw::NavigationView>,
    empty_state: bool,
) {
    let navigation = navigation.map(|navigation| navigation.downgrade());
    let body = body.downgrade();
    let feedback = feedback.downgrade();
    gtk::glib::spawn_future_local(async move {
        let result = engine.list_conflicts(account.id.clone()).await;
        #[cfg(test)]
        let result = if std::env::var_os("DRIVESYNC_SCREENSHOT_OUTPUT").is_some() {
            Ok(if account.id.0 == "screenshot-studio" {
                crate::screenshots::conflicts()
            } else {
                Vec::new()
            })
        } else {
            result
        };
        let (Some(body), Some(feedback)) = (body.upgrade(), feedback.upgrade()) else {
            return;
        };
        let group = body
            .ancestor(adw::PreferencesGroup::static_type())
            .and_downcast::<adw::PreferencesGroup>();
        if let Some(group) = &group {
            group.set_visible(result.as_ref().map_or(true, |rows| !rows.is_empty()) || empty_state);
            let title = if result.as_ref().is_ok_and(|rows| rows.is_empty()) {
                String::new()
            } else {
                gettext("Synchronization conflicts")
            };
            group.set_title(&title);
        }
        let conflicts = match result {
            Ok(rows) => rows,
            Err(_) => {
                feedback.set_label(&gettext(
                    "Conflicts could not be loaded. Check that synchronization is running.",
                ));
                return;
            }
        };
        if conflicts.is_empty() && empty_state {
            feedback.set_visible(false);
            body.append(
                &adw::StatusPage::builder()
                    .icon_name("emblem-ok-symbolic")
                    .title(gettext("No synchronization pending items"))
                    .description(gettext(
                        "There are no published problems or unresolved conflicts for this account.",
                    ))
                    .build(),
            );
            return;
        }
        feedback.set_label(&if conflicts.is_empty() {
            gettext("No unresolved conflicts.")
        } else {
            gettext("Choose which version to use. File contents are preserved before replacement.")
        });
        for conflict in conflicts {
            let row = gtk::Box::new(gtk::Orientation::Vertical, 6);
            let path = conflict
                .local_path
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|| gettext("Unidentified item"));
            row.append(
                &gtk::Label::builder()
                    .label(&path)
                    .xalign(0.0)
                    .wrap(true)
                    .selectable(true)
                    .build(),
            );
            let descriptions = [
                ("Content", gettext("The copies have different content.")),
                ("Name", gettext("The copies were renamed differently.")),
                (
                    "Parent",
                    gettext("The copies were moved to different folders."),
                ),
                ("Kind", gettext("The copies have incompatible file types.")),
                (
                    "Existence",
                    gettext("One copy is missing or trashed while the other changed."),
                ),
            ];
            let reasons = descriptions
                .iter()
                .filter(|(key, _)| conflict.reason.contains(key))
                .map(|(_, text)| text.as_str())
                .collect::<Vec<_>>();
            let reason = if reasons.is_empty() {
                gettext("The copies cannot be associated safely from the available evidence.")
            } else {
                reasons.join(" ")
            };
            row.append(
                &gtk::Label::builder()
                    .label(&reason)
                    .xalign(0.0)
                    .wrap(true)
                    .build(),
            );
            let message = gtk::Label::builder().xalign(0.0).wrap(true).build();
            row.append(&message);
            if !conflict.can_resolve {
                message.set_label(&gettext(
                    "Restore compatible file types and access before choosing a version.",
                ));
            } else if conflict.resolution_pending {
                message.set_label(&gettext(
                    "A choice is recorded. Synchronization will recheck both copies.",
                ));
            } else {
                let open = gtk::Button::with_label(&gettext("Open preserved copies"));
                open.set_visible(false);
                open.connect_clicked({
                    let path = conflict.archive_path.clone();
                    let message = message.downgrade();
                    move |button| {
                        let file = gtk::gio::File::for_path(&path);
                        let parent = button.root().and_downcast::<gtk::Window>();
                        let message = message.clone();
                        gtk::glib::spawn_future_local(async move {
                            if gtk::FileLauncher::new(Some(&file))
                                .launch_future(parent.as_ref())
                                .await
                                .is_err()
                            {
                                if let Some(label) = message.upgrade() {
                                    label.set_label(&gettext(
                                        "Preserved copies could not be opened.",
                                    ));
                                }
                            }
                        });
                    }
                });
                row.append(&open);
                let review = gtk::Button::with_label(&gettext("Review versions"));
                review.set_widget_name("conflict-review");
                row.append(&review);
                let engine = engine.clone();
                let account_label = account
                    .email
                    .clone()
                    .unwrap_or_else(|| account.provider_user_id.clone());
                let account = account.id.clone();
                let message = message.downgrade();
                let open = open.downgrade();
                let active = std::cell::RefCell::new(None);
                let navigation = navigation.clone();
                review.connect_clicked(move |button| {
                    if let Some(previous) = active.borrow_mut().take() {
                        let previous: std::rc::Rc<ConflictResolver> = previous;
                        previous.window.close();
                    }
                    let resolver = std::rc::Rc::new(ConflictResolver::new());
                    resolver
                        .window
                        .set_transient_for(button.root().and_downcast::<gtk::Window>().as_ref());
                    resolver.window.set_destroy_with_parent(true);
                    resolver.set_conflict(ConflictView {
                        id: conflict.id.0.clone(),
                        revision: conflict.revision,
                        name: path.clone(),
                        account: account_label.clone(),
                        differences: reason.clone(),
                        local: version_text(&conflict.local),
                        remote: version_text(&conflict.remote),
                    });
                    resolver.local.set_widget_name("conflict-keep-local");
                    resolver.remote.set_widget_name("conflict-keep-remote");
                    resolver.confirm.set_widget_name("conflict-confirm");
                    resolver.connect_dismissed(|| {});
                    resolver.connect_choice({
                        let engine = engine.clone();
                        let account = account.clone();
                        let message = message.clone();
                        let open = open.clone();
                        let resolver = std::rc::Rc::downgrade(&resolver);
                        let button = button.downgrade();
                        move |request| {
                            let choice = match request.choice {
                                ViewChoice::KeepLocal => ConflictChoice::KeepLocal,
                                ViewChoice::KeepRemote => ConflictChoice::KeepRemote,
                            };
                            if let Some(button) = button.upgrade() {
                                button.set_sensitive(false);
                            }
                            gtk::glib::spawn_future_local(apply_choice(
                                engine.clone(),
                                ResolveConflictRequest {
                                    account_id: account.clone(),
                                    conflict_id: drivesync_engine::models::Id(request.id),
                                    expected_revision: request.revision,
                                    choice,
                                },
                                resolver.clone(),
                                button.clone(),
                                message.clone(),
                                open.clone(),
                            ));
                        }
                    });
                    *active.borrow_mut() = Some(resolver.clone());
                    if let Some(navigation) = navigation.as_ref().and_then(|view| view.upgrade()) {
                        let toolbar = adw::ToolbarView::new();
                        toolbar.add_top_bar(&adw::HeaderBar::new());
                        let child = resolver.window.child();
                        resolver.window.set_child(gtk::Widget::NONE);
                        toolbar.set_content(child.as_ref());
                        let page = adw::NavigationPage::new(&toolbar, &gettext("Review versions"));
                        resolver.later.connect_clicked({
                            let navigation = navigation.downgrade();
                            move |_| {
                                if let Some(navigation) = navigation.upgrade() {
                                    navigation.pop();
                                }
                            }
                        });
                        page.connect_hidden(move |_| resolver.window.close());
                        navigation.push(&page);
                    } else {
                        resolver.window.present();
                    }
                });
            }
            body.append(&row);
        }
    });
}

fn version_text(version: &ConflictVersion) -> String {
    let mut facts = vec![match version.size {
        Some(size) => format!("{}: {}", gettext("Size"), gtk::glib::format_size(size)),
        None => gettext("Size unavailable"),
    }];
    if let Some(number) = version.provider_version {
        facts.push(gettext("Version {version}").replace("{version}", &number.to_string()));
    }
    if let Some(value) = &version.checksum {
        facts.push(format!("{} {}", value.algorithm, value.value));
    }
    if let Some(instant) = version.modified_at {
        if let Ok(date) = gtk::glib::DateTime::from_unix_utc(instant.unix_millis.div_euclid(1000))
            .and_then(|date| date.to_local())
            .and_then(|date| date.format("%x %X"))
        {
            facts.push(format!("{}: {}", gettext("Last modified"), date));
        }
    }
    if version.modified_at.is_none() {
        facts.push(gettext("Modification time unavailable"));
    }
    facts.join("\n")
}

async fn apply_choice(
    engine: Engine,
    request: ResolveConflictRequest,
    resolver: std::rc::Weak<ConflictResolver>,
    review: gtk::glib::WeakRef<gtk::Button>,
    message: gtk::glib::WeakRef<gtk::Label>,
    open: gtk::glib::WeakRef<gtk::Button>,
) {
    use ConflictResolverState::*;
    let show = |state| {
        if let Some(resolver) = resolver.upgrade() {
            resolver.set_state(state);
        }
        if let Some(label) = message.upgrade() {
            label.set_label(&ConflictResolver::state_text(state));
        }
    };
    let account = request.account_id.clone();
    let id = request.conflict_id.clone();
    let outcome = match engine.resolve_conflict(request).await {
        Err(ConflictError::Stale | ConflictError::NotFound) => Stale,
        Err(_) => Failed,
        Ok(()) => {
            show(Applying);
            loop {
                gtk::glib::timeout_future(std::time::Duration::from_secs(1)).await;
                if message.upgrade().is_none() {
                    return;
                }
                match engine
                    .conflict_resolution_status(account.clone(), id.clone())
                    .await
                {
                    Ok(ConflictResolutionStatus::Applying) => {}
                    Ok(ConflictResolutionStatus::Resolved) => break Resolved,
                    Ok(ConflictResolutionStatus::Stale) => break Stale,
                    Ok(ConflictResolutionStatus::Failed) | Err(_) => break Failed,
                }
            }
        }
    };
    show(outcome);
    if outcome == Resolved {
        if let Some(button) = open.upgrade() {
            button.set_visible(true);
        }
    } else if outcome == Failed {
        if let Some(button) = review.upgrade() {
            button.set_sensitive(true);
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(in crate::ui::dashboard) fn screenshot_conflicts(
    parent: &gtk::Window,
    capture: &crate::screenshots::Capture,
) {
    let view = ConflictResolver::new();
    view.window.set_transient_for(Some(parent));
    view.set_conflict(ConflictView {
        id: "demo-conflict".into(),
        revision: 1,
        name: crate::screenshots::fictional("Project proposal.odt", "Proposta do projeto.odt")
            .into(),
        account: "alex.design@example.com".into(),
        local: crate::screenshots::fictional(
            "Modified today at 10:42 · 128 KB",
            "Modificado hoje às 10:42 · 128 KB",
        )
        .into(),
        remote: crate::screenshots::fictional(
            "Modified today at 11:05 · 136 KB",
            "Modificado hoje às 11:05 · 136 KB",
        )
        .into(),
        differences: gettext("The copies have different content."),
    });
    capture.dialog(parent, &view.window, "06-conflict-resolution");
    view.window.destroy();
}
