//! Deletion notifications and explicit Yes/No review on the GTK context.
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
                    let title = match target {
                        DeletionTarget::Computer => {
                            gettext("Move these files to the computer’s trash?")
                        }
                        DeletionTarget::Remote => {
                            gettext("Move these files to the Google Drive trash?")
                        }
                    };
                    let identity = account
                        .email
                        .as_deref()
                        .or(account.display_name.as_deref())
                        .unwrap_or("DriveSync");
                    let body = format!("{identity}\n{}\n{}", gettextrs::ngettext("{} file", "{} files", batch.len() as u32).replace("{}", &batch.len().to_string()), gettext("Choose Yes to propagate these deletions. Choose No to keep the destination files."));
                    let dialog = build_dialog(&window, &title, &body, &batch);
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
    title: &str,
    body: &str,
    batch: &[DeletionRequest],
) -> adw::MessageDialog {
    let dialog = adw::MessageDialog::new(Some(parent), Some(title), Some(body));
    dialog.set_widget_name("deletion-confirmation");
    dialog.set_modal(true);
    dialog.set_destroy_with_parent(true);
    dialog.set_body_use_markup(false);
    let files = gtk::Box::new(gtk::Orientation::Vertical, 6);
    for entry in batch {
        files.append(
            &gtk::Label::builder()
                .label(entry.path.to_string_lossy())
                .xalign(0.0)
                .wrap(true)
                .selectable(true)
                .build(),
        );
    }
    let scroll = gtk::ScrolledWindow::builder()
        .child(&files)
        .min_content_height(80)
        .max_content_height(240)
        .propagate_natural_height(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();
    dialog.set_extra_child(Some(&scroll));
    dialog.add_responses(&[("no", &gettext("No")), ("yes", &gettext("Yes"))]);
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
    }];
    let dialog = build_dialog(
        parent,
        "Move files?",
        "fixture@example.invalid · 1 file",
        &requests,
    );
    assert_eq!(dialog.default_response().as_deref(), Some("no"));
    assert_eq!(dialog.close_response().as_str(), "no");
    assert_eq!(dialog.response_label("yes"), gettext("Yes"));
    assert!(!dialog.is_body_use_markup());
    dialog.present();
    capture(dialog.upcast_ref(), "deletion-confirmation");
    dialog.response("no");
    dialog.destroy();
}
