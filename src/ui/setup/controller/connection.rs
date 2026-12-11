use super::*;

impl Controller {
    pub(super) fn disconnect(self: &Rc<Self>) {
        let Some(account) = self.state.borrow().account.clone() else {
            return;
        };
        let Some(window) = self.view.window() else {
            return;
        };
        self.state.borrow_mut().busy = true;
        self.render();
        let owner = self.clone();
        crate::application::accounts::disconnect(
            &self.context,
            window.upcast_ref(),
            &account,
            Rc::new(move |event| {
                use crate::application::accounts::DisconnectEvent;
                let mut state = owner.state.borrow_mut();
                state.busy = false;
                match event {
                    DisconnectEvent::Cancelled => (),
                    DisconnectEvent::Failed(message) => state.feedback = message,
                    DisconnectEvent::Disconnected { draft_removed } => {
                        if draft_removed {
                            let closing = state.closing;
                            *state = SetupState {
                                closing,
                                ..Default::default()
                            };
                        }
                        state.feedback = if draft_removed {
                            gettext("Account disconnected.")
                        } else {
                            gettext(
                                "Account disconnected. The saved setup draft could not be removed.",
                            )
                        };
                    }
                }
                let closing = state.closing;
                drop(state);
                if closing {
                    owner.finish_close_if_idle();
                } else if !owner.state.borrow().closed {
                    owner.render();
                }
            }),
        );
    }
    pub(super) fn cancel_sign_in(&self) {
        let Some(engine) = self.engine() else {
            return;
        };
        let attempt = self.state.borrow().attempt.clone();
        if let Some(id) = attempt {
            if !accounts::cancel(&engine, id) {
                self.state.borrow_mut().feedback =
                    gettext("Your account is being saved. Please wait.");
                self.render();
                return;
            }
        }
        let mut state = self.state.borrow_mut();
        state.generation += 1;
        state.authorization_url = None;
        state.feedback = gettext("Cancelling sign-in…");
        drop(state);
        self.render();
    }
    /// Normal close and app Quit wait for sign-in cancellation before closing.
    pub(super) fn request_close(self: &Rc<Self>) {
        if self.finishing.get() {
            self.state.borrow_mut().closing = true;
            return;
        }
        {
            let mut state = self.state.borrow_mut();
            if state.closed || state.closing {
                return;
            }
            state.closing = true;
            state.busy = true;
            state.generation += 1;
            state.authorization_url = None;
            state.feedback = gettext("Finishing sign-in before closing…");
            if let (Some(engine), Some(id)) = (self.engine(), state.attempt.clone()) {
                accounts::cancel(&engine, id);
            }
        }
        if let Some(task) = self.remote_open_task.borrow_mut().take() {
            task.abort();
        }
        let picker = self.remote_picker.borrow_mut().take();
        if let Some(picker) = picker {
            picker.cancel();
        }
        if self.hold.borrow().is_none() {
            if let Some(app) = self.view.window().and_then(|window| window.application()) {
                *self.hold.borrow_mut() = Some(app.hold());
            }
        }
        self.render();
        self.finish_close_if_idle();
    }
    pub(super) fn finish_close_if_idle(self: &Rc<Self>) {
        if !self.state.borrow().closing || self.finishing.get() || self.state.borrow().signing_in {
            return;
        }
        *self.state.borrow_mut() = SetupState {
            closed: true,
            ..Default::default()
        };
        if let Some(window) = self.view.window() {
            let app = window.application();
            window.destroy();
            if !self.separate_window {
                if let Some(app) = app {
                    app.quit();
                }
            }
        }
        self.hold.borrow_mut().take();
    }
    pub(super) fn create_credentials(self: &Rc<Self>) {
        let owner = self.clone();
        gtk::glib::spawn_future_local(async move {
            if accounts::open_personal_credentials().await.is_err() {
                owner.state.borrow_mut().feedback = gettext("Could not open the browser. Visit console.cloud.google.com/auth/overview/personal, create a Desktop client and enable Google Drive API. Download its JSON and import it here.");
            } else {
                owner.state.borrow_mut().feedback = gettext("Create credentials with the Google account you want to sync. Download the Desktop JSON before closing Google's dialog, then import it here. If the page is unavailable, open Google Auth Platform, create a Personal project and Desktop client, and enable Google Drive API.");
            }
            if !owner.state.borrow().closed {
                owner.render();
            }
        });
    }
    pub(super) fn import_credentials(self: &Rc<Self>) {
        let Some(window) = self.view.window() else {
            return;
        };
        let picker = gtk::FileDialog::builder()
            .title(gettext("Import personal Google credentials"))
            .modal(true)
            .build();
        let filter = gtk::FileFilter::new();
        filter.set_name(Some(&gettext("JSON credentials")));
        filter.add_pattern("*.json");
        let filters = gtk::gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);
        picker.set_filters(Some(&filters));
        self.state.borrow_mut().busy = true;
        let generation = self.state.borrow().generation;
        self.render();
        let owner = self.clone();
        gtk::glib::spawn_future_local(async move {
            let selected = picker.open_future(Some(&window)).await;
            if owner.state.borrow().closed
                || owner.state.borrow().closing
                || owner.state.borrow().generation != generation
            {
                return;
            }
            owner.state.borrow_mut().busy = false;
            match selected {
                Ok(file) => match file.path() {
                    Some(path) => {
                        owner.connect_with_file(Some(path));
                        return;
                    }
                    None => {
                        owner.state.borrow_mut().feedback =
                            gettext("Select a local Desktop OAuth JSON file.")
                    }
                },
                Err(error)
                    if error.matches(gtk::DialogError::Dismissed)
                        || error.matches(gtk::DialogError::Cancelled) => {}
                Err(_) => {
                    owner.state.borrow_mut().feedback =
                        gettext("The credentials file could not be opened. Try again.")
                }
            }
            owner.render();
        });
    }
    pub(super) fn connect(self: &Rc<Self>) {
        self.connect_with_file(None);
    }
    fn connect_with_file(self: &Rc<Self>, file: Option<std::path::PathBuf>) {
        let Some(engine) = self.engine() else {
            return;
        };
        let method = self
            .state
            .borrow()
            .provider
            .as_ref()
            .map(|v| v.connection_method);
        if method != Some(ConnectionMethod::Google) {
            return;
        }
        let generation = {
            let mut state = self.state.borrow_mut();
            state.busy = true;
            state.signing_in = true;
            state.feedback.clear();
            state.generation += 1;
            state.generation
        };
        self.render();
        let owner = self.clone();
        let account_id = self
            .state
            .borrow()
            .account
            .as_ref()
            .map(|account| account.id.clone());
        gtk::glib::spawn_future_local(async move {
            let begin = match file {
                Some(path) => accounts::begin_personal(&engine, account_id, path).await,
                None => accounts::begin(&engine, account_id).await,
            };
            let result = match begin {
                Ok(begin) => {
                    let id = begin.connection_id;
                    let cancelled = {
                        let mut state = owner.state.borrow_mut();
                        state.attempt = Some(id.clone());
                        state.closed || state.closing || state.generation != generation
                    };
                    if cancelled {
                        accounts::cancel(&engine, id.clone());
                    } else {
                        *owner.context.pending.borrow_mut() = Some(id.clone());
                        owner.state.borrow_mut().authorization_url =
                            Some(begin.authorization_url.clone());
                        owner.state.borrow_mut().feedback.clear();
                        owner.render();
                        let launching = Rc::downgrade(&owner);
                        gtk::glib::spawn_future_local(async move {
                            if accounts::open_authorization_url(&begin.authorization_url)
                                .await
                                .is_err()
                            {
                                if let Some(owner) = launching.upgrade() {
                                    if !owner.state.borrow().closed && !owner.state.borrow().closing
                                    {
                                        owner.state.borrow_mut().feedback = gettext("Could not open the browser. Copy the link to continue.");
                                        owner.render();
                                    }
                                }
                            }
                        });
                    }
                    let result = accounts::finish(&engine, id.clone()).await;
                    if owner.context.pending.borrow().as_ref() == Some(&id) {
                        owner.context.pending.borrow_mut().take();
                    }
                    result
                }
                Err(error) => Err(error),
            };
            if owner.preserve_completed_account(&result).await {
                return;
            }
            owner.finish_connection(result, generation);
            if owner.state.borrow().closing {
                owner.finish_close_if_idle();
            } else if !owner.state.borrow().closed {
                owner.render();
            }
        });
    }
    /// Records a late durable account before close releases the setup state.
    pub(super) fn finish_connection(
        &self,
        result: drivesync_engine::EngineResult<drivesync_engine::FinishGoogleSignInResult>,
        generation: u64,
    ) {
        let mut state = self.state.borrow_mut();
        state.busy = false;
        state.signing_in = false;
        state.attempt = None;
        state.authorization_url = None;
        match result {
            Ok(result) => {
                // A commit can win cancellation. Track it before close cleanup.
                if state
                    .account
                    .as_ref()
                    .is_some_and(|account| account.id != result.account.id)
                {
                    state.draft = setup::SetupDraft::default();
                    state.remote_folder = None;
                }
                state.remote_authorization_required = false;
                state.account = Some(result.account);
                state.step = Step::Connection;
                state.feedback = gettext("Account connected. Continue to choose folders.");
            }
            Err(error) if state.generation == generation => {
                state.feedback = crate::core::error_messages::engine_error(&error)
            }
            Err(_) => state.feedback = gettext("Sign-in cancelled."),
        }
    }
}
