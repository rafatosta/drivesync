//! Account-scoped trash review on the GTK context.
use super::Context;
use adw::{
    gtk::{self, gio, glib},
    prelude::*,
};
use drivesync_engine::{DeletionRequest, DeletionTarget, ListAccountsRequest};
use gettextrs::gettext;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn install(app: &adw::Application, window: &gtk::Window, context: &Context) {
    let app = app.downgrade();
    let window = window.downgrade();
    let context = context.clone();
    glib::spawn_future_local(async move {
        let mut notified = BTreeMap::<String, Vec<String>>::new();
        loop {
            glib::timeout_future_seconds(2).await;
            let (Some(app), Some(window)) = (app.upgrade(), window.upgrade()) else {
                break;
            };
            let Some(engine) = context.engine.borrow().clone() else {
                continue;
            };
            let Ok(accounts) = engine
                .list_accounts(ListAccountsRequest { provider: None })
                .await
            else {
                continue;
            };
            let mut active = BTreeSet::new();
            for account in accounts.accounts {
                let key = format!("deletions-{}", account.id.0);
                active.insert(key.clone());
                let Ok(pending) = engine.pending_deletions(account.id.clone()).await else {
                    continue;
                };
                if pending.is_empty() {
                    app.withdraw_notification(&key);
                    notified.remove(&key);
                    continue;
                }
                let ids: Vec<_> = pending.iter().map(|entry| entry.id.clone()).collect();
                if notified.get(&key) != Some(&ids) {
                    let notice = gio::Notification::new(&gettext("Confirm deletions"));
                    let identity = account
                        .email
                        .as_deref()
                        .or(account.display_name.as_deref())
                        .unwrap_or("DriveSync");
                    notice.set_body(Some(&format!("{} · {}", identity, gettext("Files are waiting for your confirmation. No deletion will be propagated without your answer."))));
                    notice.set_default_action("app.show");
                    notice.add_button(&gettext("Review"), "app.show");
                    app.send_notification(Some(&key), &notice);
                    notified.insert(key.clone(), ids);
                }
                if !window.is_visible() || window.widget_name() == "drivesync-account-setup" {
                    continue;
                }
                // Each response covers exactly the displayed account, target and IDs.
                for target in [DeletionTarget::Computer, DeletionTarget::Remote] {
                    let batch: Vec<_> = pending
                        .iter()
                        .filter(|entry| entry.target == target)
                        .take(1000)
                        .cloned()
                        .collect();
                    if batch.is_empty() {
                        continue;
                    }
                    let identity = account
                        .email
                        .as_deref()
                        .or(account.display_name.as_deref())
                        .unwrap_or("DriveSync");
                    let dialog = build_dialog(&window, identity, target, &batch);
                    let response = dialog.choose_future().await;
                    let ids = batch.into_iter().map(|entry| entry.id).collect();
                    match engine
                        .answer_deletions(account.id.clone(), ids, response == "yes")
                        .await
                    {
                        Ok(true) => {}
                        _ => {
                            let notice =
                                gio::Notification::new(&gettext("The deletion list changed"));
                            notice.set_body(Some(&gettext(
                                "No new permission was granted. Review the current files again.",
                            )));
                            app.send_notification(Some(&key), &notice);
                        }
                    }
                }
                app.withdraw_notification(&key);
                notified.remove(&key);
            }
            notified.retain(|key, _| {
                if active.contains(key) {
                    true
                } else {
                    app.withdraw_notification(key);
                    false
                }
            });
        }
    });
}

fn build_dialog(
    parent: &gtk::Window,
    identity: &str,
    target: DeletionTarget,
    batch: &[DeletionRequest],
) -> adw::MessageDialog {
    let count = batch.len() as u32;
    let title = gettextrs::ngettext("Move File to Trash?", "Move {} Files to Trash?", count)
        .replace("{}", &count.to_string());
    let body = match target {
        DeletionTarget::Remote => gettextrs::ngettext(
            "A locally removed file will also be moved to the Google Drive trash.",
            "These locally removed files will also be moved to the Google Drive trash.",
            count,
        ),
        DeletionTarget::Computer => gettextrs::ngettext(
            "A file removed from Google Drive will also be moved to the local trash.",
            "These files removed from Google Drive will also be moved to the local trash.",
            count,
        ),
    };
    let body = format!(
        "{body}\n\n{}",
        gettext("Keeping these items restores the deleted copies and preserves both sides.")
    );
    let dialog = adw::MessageDialog::new(Some(parent), Some(&title), Some(&body));
    dialog.set_widget_name("deletion-confirmation");
    dialog.set_modal(true);
    dialog.set_destroy_with_parent(true);
    dialog.set_body_use_markup(false);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
    let account = adw::ActionRow::builder()
        .title(match target {
            DeletionTarget::Remote => gettext("Google Drive"),
            DeletionTarget::Computer => gettext("Local Trash"),
        })
        .subtitle(identity)
        .build();
    account.set_use_markup(false);
    account.add_prefix(&gtk::Image::from_icon_name("drive-harddisk-symbolic"));
    let account_list = gtk::ListBox::new();
    account_list.set_selection_mode(gtk::SelectionMode::None);
    account_list.add_css_class("boxed-list");
    account_list.append(&account);
    content.append(&account_list);
    let files = gtk::ListBox::new();
    files.set_selection_mode(gtk::SelectionMode::None);
    files.add_css_class("boxed-list");
    for entry in batch {
        let row = adw::ActionRow::builder().title(&entry.display_name).build();
        row.set_use_markup(false);
        row.set_title_lines(1);
        row.set_tooltip_text(Some(&entry.path.to_string_lossy()));
        let icon = if entry.is_directory {
            "folder-symbolic"
        } else {
            "text-x-generic-symbolic"
        };
        row.add_prefix(&gtk::Image::from_icon_name(icon));
        files.append(&row);
    }
    let scroll = gtk::ScrolledWindow::builder()
        .child(&files)
        .max_content_height(240)
        .propagate_natural_height(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();
    content.append(&scroll);
    dialog.set_extra_child(Some(&content));
    dialog.add_responses(&[
        ("no", &gettextrs::ngettext("Keep File", "Keep Files", count)),
        ("yes", &gettext("Move to Trash")),
    ]);
    dialog.set_default_response(Some("no"));
    dialog.set_close_response("no");
    dialog.set_response_appearance("yes", adw::ResponseAppearance::Destructive);
    dialog
}

#[cfg(test)]
pub(super) fn exercise(parent: &gtk::Window, capture: impl Fn(&gtk::Window, &str)) {
    let requests = vec![DeletionRequest {
        id: "fixture-consent".into(),
        path: "Folder/<literal>&file.txt".into(),
        target: DeletionTarget::Remote,
        display_name: "<literal>&file.txt".into(),
        is_directory: false,
    }];
    let dialog = build_dialog(
        parent,
        "fixture@example.invalid",
        DeletionTarget::Remote,
        &requests,
    );
    assert_eq!(dialog.default_response().as_deref(), Some("no"));
    assert_eq!(dialog.close_response().as_str(), "no");
    assert_eq!(dialog.response_label("yes"), gettext("Move to Trash"));
    assert!(!dialog.is_body_use_markup());
    dialog.present();
    capture(dialog.upcast_ref(), "deletion-confirmation");
    dialog.response("no");
    dialog.destroy();
    let requests: Vec<_> = (0..12)
        .map(|index| DeletionRequest {
            id: format!("fixture-{index}"),
            path: format!("Folder/File {index}.txt.dsync").into(),
            target: DeletionTarget::Computer,
            display_name: format!("File {index}.txt"),
            is_directory: index == 0,
        })
        .collect();
    let dialog = build_dialog(
        parent,
        "fixture@example.invalid",
        DeletionTarget::Computer,
        &requests,
    );
    assert_eq!(
        dialog.heading().as_deref(),
        Some(
            gettextrs::ngettext("Move File to Trash?", "Move {} Files to Trash?", 12)
                .replace("{}", "12")
                .as_str()
        )
    );
    assert_eq!(dialog.response_label("no"), gettext("Keep Files"));
    assert_eq!(
        dialog.response_appearance("yes"),
        adw::ResponseAppearance::Destructive
    );
    dialog.present();
    capture(dialog.upcast_ref(), "deletion-confirmation-multiple");
    dialog.response("no");
    dialog.destroy();
}

/// Renders the real confirmations without installing the deletion controller.
#[cfg(test)]
pub(crate) fn screenshot_dialogs(parent: &gtk::Window, capture: &crate::screenshots::Capture) {
    let target = DeletionTarget::Remote;
    let batch = vec![DeletionRequest {
        id: "demo-trash".into(),
        path: crate::screenshots::fictional("Travel itinerary.pdf", "Roteiro de viagem.pdf").into(),
        target,
        display_name: crate::screenshots::fictional(
            "Travel itinerary.pdf",
            "Roteiro de viagem.pdf",
        )
        .into(),
        is_directory: false,
    }];
    let dialog = build_dialog(parent, "alex.silva@example.com", target, &batch);
    dialog.present();
    capture.dialog(parent, dialog.upcast_ref(), "09-deletion-confirmation");
    dialog.destroy();
}
