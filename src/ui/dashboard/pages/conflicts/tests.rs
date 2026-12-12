use super::*;
fn named(widget: &gtk::Widget, name: &str) -> Option<gtk::Widget> {
    if widget.widget_name() == name {
        return Some(widget.clone());
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        if let Some(found) = named(&current, name) {
            return Some(found);
        }
        child = current.next_sibling();
    }
    None
}
#[test]
#[ignore = "requires real isolated stage8 conflict, authorized Devel credentials and a GTK display"]
fn real_conflict_button_submits_reviewed_choice_and_preserves_both_versions() {
    adw::init().unwrap();
    gtk::glib::MainContext::default().block_on(async {
        let env = |k: &str| std::env::var(k).expect(k);
        let local = std::path::PathBuf::from(env("DRIVESYNC_STAGE8_LOCAL_ROOT"));
        assert!(local
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("DriveSync-stage8-validation-"));
        let engine = Engine::open(drivesync_engine::EngineConfig {
            data_directory: env("DRIVESYNC_REAL_ACCOUNTS_DIRECTORY").into(),
            application_id: "com.rtosta.DriveSync.Devel".into(),
            google_oauth_file: Some(env("DRIVESYNC_REAL_OAUTH_FILE").into()),
        })
        .await
        .unwrap();
        let accounts = engine
            .list_accounts(drivesync_engine::ListAccountsRequest { provider: None })
            .await
            .unwrap();
        let selected = accounts
            .accounts
            .into_iter()
            .filter(|a| a.email.as_deref() == Some("rtosta.coc@gmail.com"))
            .collect::<Vec<_>>();
        assert_eq!(selected.len(), 1);
        let account = selected[0].clone();
        engine
            .start_synchronization(drivesync_engine::StartSynchronizationRequest {
                max_concurrent_operations: std::num::NonZeroUsize::MIN,
                on_demand: false,
                account_id: account.id.clone(),
                local_root: local.clone(),
                remote_root_id: drivesync_engine::models::RemoteId(env(
                    "DRIVESYNC_STAGE8_REMOTE_ROOT",
                )),
            })
            .await
            .unwrap();
        // Allow startup captures to replace stale persisted evidence before reviewing a choice.
        gtk::glib::timeout_future(std::time::Duration::from_secs(6)).await;
        let rows = engine.list_conflicts(account.id.clone()).await.unwrap();
        assert_eq!(rows.len(), 1);
        let conflict = rows[0].clone();
        assert_eq!(
            engine
                .resolve_conflict(ResolveConflictRequest {
                    account_id: account.id.clone(),
                    conflict_id: conflict.id.clone(),
                    expected_revision: conflict.revision - 1,
                    choice: ConflictChoice::KeepLocal
                })
                .await,
            Err(drivesync_engine::conflicts::ConflictError::Stale)
        );
        assert!(engine
            .resolve_conflict(ResolveConflictRequest {
                account_id: drivesync_engine::AccountId("unrelated-account".into()),
                conflict_id: conflict.id.clone(),
                expected_revision: conflict.revision,
                choice: ConflictChoice::KeepLocal
            })
            .await
            .is_err());
        let parent = gtk::Window::new();
        let button = gtk::Button::with_label("review");
        parent.set_child(Some(&button));
        parent.present();
        let dialog = present(&button, engine.clone(), account.clone());
        let mut clicked = false;
        for _ in 0..200 {
            if let Some(review) = named(dialog.upcast_ref(), "conflict-review") {
                review.downcast::<gtk::Button>().unwrap().emit_clicked();
                let resolver = gtk::Window::list_toplevels()
                    .into_iter()
                    .find(|window| named(window, "conflict-keep-local").is_some())
                    .unwrap();
                let button = named(&resolver, "conflict-keep-local").unwrap();
                button
                    .downcast::<gtk::CheckButton>()
                    .unwrap()
                    .set_active(true);
                named(&resolver, "conflict-confirm")
                    .unwrap()
                    .downcast::<gtk::Button>()
                    .unwrap()
                    .emit_clicked();
                gtk::Window::list_toplevels()
                    .into_iter()
                    .find_map(|window| window.downcast::<adw::MessageDialog>().ok())
                    .unwrap()
                    .response("replace");
                clicked = true;
                break;
            }
            gtk::glib::timeout_future(std::time::Duration::from_millis(50)).await;
        }
        assert!(clicked, "real conflict choice button was not populated");
        let mut finished = false;
        for _ in 0..120 {
            if engine
                .list_conflicts(account.id.clone())
                .await
                .unwrap()
                .is_empty()
            {
                finished = true;
                break;
            }
            gtk::glib::timeout_future(std::time::Duration::from_secs(1)).await;
        }
        assert!(finished, "GUI choice did not converge");
        assert_eq!(std::fs::read(local.join("file.bin")).unwrap(), b"local008");
        let archive = local.join(".drivesync/conflicts").join(conflict.id.0);
        assert_eq!(
            std::fs::read(archive.join("local.bin")).unwrap(),
            b"local008"
        );
        assert_eq!(
            std::fs::read(archive.join("remote.bin")).unwrap(),
            b"remote08"
        );
        engine.stop_synchronization(account.id).await.unwrap();
        dialog.close();
        parent.close();
    });
}
