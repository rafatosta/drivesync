use super::*;

impl Controller {
    pub(super) fn finish_setup(self: &Rc<Self>) {
        if !self.state.borrow().can_finish() {
            return;
        }
        let Some(engine) = self.engine() else {
            self.state.borrow_mut().feedback =
                gettext("The account service is unavailable. Try again.");
            self.render();
            return;
        };
        let value = {
            let state = self.state.borrow();
            crate::services::configuration::Configuration {
                on_demand: state.on_demand,
                preferences: state.preferences,
                account_id: state.account.as_ref().unwrap().id.clone(),
                local_uri: state.draft.local_uri.clone().unwrap(),
                local_display_path: setup::display_path(state.draft.local_uri.as_deref().unwrap()),
                remote_id: state.remote_folder.as_ref().unwrap().folder.id.0.clone(),
                remote_path: state.remote_path().unwrap(),
            }
        };
        let nickname = self.state.borrow().account_nickname.clone();
        self.finishing.set(true);
        self.state.borrow_mut().busy = true;
        self.state.borrow_mut().feedback = gettext("Checking and saving configuration…");
        self.render();
        let owner = self.clone();
        gtk::glib::spawn_future_local(async move {
            #[cfg(test)]
            let result = if owner.remote_fixture.get() {
                match setup::check_local_folder(&value.local_uri).await {
                    Ok(()) => {
                        crate::services::configuration::seed_for_test(&value).await;
                        Ok(value)
                    }
                    Err(_) => Err(gettext(
                        "The selected folder is unavailable. Choose another folder.",
                    )),
                }
            } else {
                crate::services::configuration::save_checked_with_nickname(
                    &engine, value, &nickname,
                )
                .await
            };
            #[cfg(not(test))]
            let result = crate::services::configuration::save_checked_with_nickname(
                &engine, value, &nickname,
            )
            .await;
            owner.finishing.set(false);
            match result {
                Ok(_value) => {
                    crate::services::desktop_integration::refresh_accounts(
                        &owner.context.desktop,
                        &engine,
                    )
                    .await;
                    let close = owner.state.borrow().closing;
                    owner.state.borrow_mut().closed = true;
                    owner
                        .context
                        .navigation_generation
                        .set(owner.context.navigation_generation.get().wrapping_add(1));
                    if owner.separate_window {
                        let _ = owner.navigation.activate_action("dashboard.refresh", None);
                    } else {
                        crate::application::navigation::show_dashboard(
                            &owner.context,
                            &owner.navigation,
                            &owner.toasts,
                        );
                    }
                    if close || owner.separate_window {
                        if let Some(window) = owner.view.window() {
                            window.close();
                        }
                    }
                }
                Err(message) => {
                    owner.state.borrow_mut().busy = false;
                    owner.state.borrow_mut().feedback = message;
                    if owner.state.borrow().closing {
                        owner.finish_close_if_idle();
                    } else {
                        owner.render();
                    }
                }
            }
        });
    }
    pub(super) fn review(self: &Rc<Self>) {
        let Some(uri) = self.state.borrow().draft.local_uri.clone() else {
            return;
        };
        self.state.borrow_mut().busy = true;
        self.render();
        let owner = self.clone();
        gtk::glib::spawn_future_local(async move {
            if setup::check_local_folder(&uri).await.is_err() {
                owner.state.borrow_mut().feedback =
                    gettext("The selected folder is unavailable. Choose another folder.");
            } else if !owner.state.borrow().closed && !owner.state.borrow().closing {
                owner.state.borrow_mut().step = Step::Review;
            }
            owner.state.borrow_mut().busy = false;
            if !owner.state.borrow().closed && !owner.state.borrow().closing {
                owner.render();
            }
        });
    }
}
