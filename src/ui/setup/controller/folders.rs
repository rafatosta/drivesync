use super::*;

impl Controller {
    /// Resolves the selected account's real root without blocking GTK.
    pub(super) fn choose_remote(self: &Rc<Self>) {
        let (provider, account, generation) = {
            let mut state = self.state.borrow_mut();
            if state.step != Step::Folders || !state.authorized() {
                return;
            }
            let provider = state.provider.clone().unwrap();
            let account = state.account.clone().unwrap();
            state.busy = true;
            state.feedback = gettext("Loading remote folders…");
            state.generation += 1;
            (provider, account, state.generation)
        };
        self.render();
        #[cfg(test)]
        if self.remote_fixture.get() {
            let source = crate::ui::components::remote_folder_picker::MockFolderSource::default();
            self.present_remote_picker(
                provider,
                account,
                generation,
                source.root(),
                source,
                Rc::default(),
            );
            return;
        }
        let Some(engine) = self.engine() else {
            self.state.borrow_mut().busy = false;
            self.state.borrow_mut().feedback =
                gettext("The account service is unavailable. Try again.");
            self.render();
            return;
        };
        let owner = Rc::downgrade(self);
        let task = gtk::glib::spawn_future_local(async move {
            let result =
                crate::ui::components::remote_folder_picker::engine_source::EngineFolderSource::open(engine, account.id.clone()).await;
            let Some(owner) = owner.upgrade() else {
                return;
            };
            if !owner
                .state
                .borrow()
                .remote_response_is_current(generation, &account.id)
            {
                return;
            }
            match result {
                Ok((root, source)) => {
                    let needs_authorization = source.authorization_required();
                    owner.present_remote_picker(
                        provider,
                        account,
                        generation,
                        root,
                        source,
                        needs_authorization,
                    );
                }
                Err(error) => {
                    let recovery = if error.kind
                        == drivesync_engine::EngineErrorKind::RemoteFolder(
                            drivesync_engine::RemoteFolderErrorKind::ApiDisabled,
                        ) {
                        error.recovery_url.clone()
                    } else {
                        None
                    };
                    {
                        let mut state = owner.state.borrow_mut();
                        state.busy = false;
                        if crate::ui::components::remote_folder_picker::engine_source::needs_authorization(&error) {
                            state.require_remote_authorization();
                        } else {
                            state.feedback = crate::core::error_messages::engine_error(&error);
                        }
                    }
                    owner.render();
                    if let Some(url) = recovery {
                        let opened = accounts::open_drive_api_activation(url.as_str()).await;
                        if owner
                            .state
                            .borrow()
                            .remote_response_is_current(generation, &account.id)
                        {
                            owner.state.borrow_mut().feedback = if opened.is_ok() {
                                gettext("Google Drive API is disabled. Its activation page was opened in your browser. Click Enable, wait a few minutes, then choose the remote folder again.")
                            } else {
                                format!("{}\n{}", gettext("Could not open the activation page. Open this link in your browser, enable Google Drive API, then choose the remote folder again:"), url.as_str())
                            };
                            owner.render();
                        }
                    }
                }
            }
        });
        *self.remote_open_task.borrow_mut() = Some(task);
    }
    /// Only this caller knows how remote data is obtained; the picker sees a source.
    pub(super) fn present_remote_picker(
        self: &Rc<Self>,
        provider: RegisteredProvider,
        account: Account,
        generation: u64,
        root: crate::ui::components::remote_folder_picker::RemoteFolder,
        source: impl crate::ui::components::remote_folder_picker::RemoteFolderSource + 'static,
        needs_authorization: Rc<Cell<bool>>,
    ) {
        use crate::ui::components::remote_folder_picker::{
            RemoteFolderPicker, RemoteFolderPickerConfig,
        };
        let Some(window) = self.view.window() else {
            return;
        };
        self.state.borrow_mut().feedback.clear();
        self.render();
        let picker = RemoteFolderPicker::new(
            RemoteFolderPickerConfig {
                provider_name: provider.name,
                provider_icon_svg: provider.icon_svg.into(),
                account_label: account
                    .email
                    .as_deref()
                    .or(account.display_name.as_deref())
                    .unwrap_or(&account.provider_user_id)
                    .into(),
                root,
            },
            source,
        );
        let owner = Rc::downgrade(self);
        picker.connect_response(move |result| {
            if let Some(owner) = owner.upgrade() {
                let mut state = owner.state.borrow_mut();
                if !state.remote_response_is_current(generation, &account.id) {
                    return;
                }
                if needs_authorization.get() {
                    state.busy = false;
                    state.require_remote_authorization();
                } else {
                    state.finish_remote_choice(generation, &account.id, result);
                }
                drop(state);
                owner.remote_picker.borrow_mut().take();
                owner.render();
            }
        });
        picker.present(&window);
        *self.remote_picker.borrow_mut() = Some(picker);
    }
    pub(super) fn choose_local(self: &Rc<Self>) {
        let Some(window) = self.view.window() else {
            return;
        };
        self.state.borrow_mut().busy = true;
        self.render();
        let picker = gtk::FileDialog::builder()
            .title(gettext("Choose local folder"))
            .modal(true)
            .build();
        if let Some(uri) = self.state.borrow().draft.local_uri.as_deref() {
            picker.set_initial_folder(Some(&gtk::gio::File::for_uri(uri)));
        }
        let owner = self.clone();
        let weak_window = window.downgrade();
        gtk::glib::spawn_future_local(async move {
            let Some(window) = weak_window.upgrade() else {
                return;
            };
            let result = picker.select_folder_future(Some(&window)).await;
            drop(window);
            if owner.state.borrow().closed || owner.state.borrow().closing {
                return;
            }
            match result {
                Ok(file) => {
                    let uri = file.uri().to_string();
                    if setup::check_local_folder(&uri).await.is_err() {
                        owner.state.borrow_mut().feedback =
                            gettext("The selected folder is unavailable. Choose another folder.");
                    } else {
                        owner.state.borrow_mut().draft.local_uri = Some(uri);
                        owner.state.borrow_mut().feedback = gettext(
                            "Local folder selected. Nothing is saved until setup is completed.",
                        );
                    }
                }
                Err(error)
                    if error.matches(gtk::DialogError::Dismissed)
                        || error.matches(gtk::DialogError::Cancelled) => {}
                Err(_) => {
                    owner.state.borrow_mut().feedback =
                        gettext("The folder chooser could not be opened. Try again.")
                }
            }
            owner.state.borrow_mut().busy = false;
            if !owner.state.borrow().closed && !owner.state.borrow().closing {
                owner.render();
            }
        });
    }
    /// Existing completed identities return to the dashboard without replacing setup.
    pub(super) async fn preserve_completed_account(
        self: &Rc<Self>,
        result: &drivesync_engine::EngineResult<drivesync_engine::FinishGoogleSignInResult>,
    ) -> bool {
        let Ok(result) = result else {
            return false;
        };
        let saved = crate::services::configuration::load(&result.account.id).await;
        if matches!(saved, Ok(None)) {
            return false;
        }
        let close = self.state.borrow().closing;
        self.state.borrow_mut().closed = true;
        self.state.borrow_mut().signing_in = false;
        if !self.separate_window {
            crate::application::navigation::show_dashboard(
                &self.context,
                &self.navigation,
                &self.toasts,
            );
        }
        if saved.is_err() {
            crate::application::navigation::reload_accounts(
                &self.context,
                &self.navigation,
                &self.toasts,
                None,
            );
        } else {
            self.toasts.add_toast(adw::Toast::new(&gettext(
                "This account is already configured. Change its folders in Preferences.",
            )));
        }
        if close || self.separate_window {
            if let Some(window) = self.view.window() {
                window.close();
            }
        }
        true
    }
}
