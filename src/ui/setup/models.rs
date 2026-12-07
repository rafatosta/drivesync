//! Setup navigation and operation state, independent of widget structure.
use crate::services::setup::{RegisteredProvider, SetupDraft};
use crate::ui::components::remote_folder_picker::{RemoteFolderLocation, RemoteFolderPickerResult};
use drivesync_engine::{Account, AccountState, GoogleSignInId};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Step {
    #[default]
    Provider,
    Connection,
    Folders,
    Preferences,
    Review,
}
impl Step {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Provider => "provider",
            Self::Connection => "connection",
            Self::Folders => "folders",
            Self::Preferences => "preferences",
            Self::Review => "review",
        }
    }
    pub(super) fn title(self) -> String {
        match self {
            Self::Provider => gettextrs::gettext("1 of 5 · Choose provider"),
            Self::Connection => gettextrs::gettext("2 of 5 · Connect account"),
            Self::Folders => gettextrs::gettext("3 of 5 · Choose folders"),
            Self::Preferences => gettextrs::gettext("4 of 5 · Account preferences"),
            Self::Review => gettextrs::gettext("5 of 5 · Review configuration"),
        }
    }
}
/// One account's setup state. Provider changes cannot reuse another identity.
#[derive(Default)]
pub(super) struct SetupState {
    pub(crate) step: Step,
    pub(crate) on_demand: bool,
    pub(crate) preferences: drivesync_engine::SynchronizationPreferences,
    pub(crate) provider: Option<RegisteredProvider>,
    pub(crate) account: Option<Account>,
    pub(crate) draft: SetupDraft,
    /// Empty keeps the current local display name; edits remain in memory until completion.
    pub(crate) account_nickname: String,
    /// Current setup only; folder selection is account configuration only.
    pub(crate) remote_folder: Option<RemoteFolderLocation>,
    pub(crate) remote_authorization_required: bool,
    pub(crate) busy: bool,
    pub(crate) signing_in: bool,
    pub(crate) closed: bool,
    pub(crate) closing: bool,
    pub(crate) attempt: Option<GoogleSignInId>,
    pub(crate) authorization_url: Option<String>,
    pub(crate) feedback: String,
    /// Invalidates asynchronous results after cancellation or a newer operation.
    pub(crate) generation: u64,
}
impl SetupState {
    pub(crate) fn select_provider(&mut self, provider: RegisteredProvider) {
        if self
            .provider
            .as_ref()
            .is_some_and(|old| old.id != provider.id)
            || self
                .account
                .as_ref()
                .is_some_and(|account| account.provider != provider.id)
        {
            self.account = None;
            self.draft = SetupDraft::default();
            self.on_demand = false;
            self.preferences = Default::default();
            self.account_nickname.clear();
            self.remote_folder = None;
            self.remote_authorization_required = false;
            self.generation += 1;
        }
        self.provider = Some(provider);
    }
    pub(crate) fn can_continue(&self) -> bool {
        !self.busy
            && !self.closed
            && !self.closing
            && self.provider.is_some()
            && match self.step {
                Step::Provider => self.provider.is_some(),
                Step::Connection => self.authorized(),
                Step::Folders => {
                    self.authorized()
                        && self.draft.local_uri.is_some()
                        && self.remote_folder.is_some()
                }
                Step::Preferences => {
                    self.authorized()
                        && self.draft.local_uri.is_some()
                        && self.remote_folder.is_some()
                }
                Step::Review => false,
            }
    }
    /// Applies only a response for the still-active account and operation.
    /// Cancellation keeps the previous selection; closing invalidates the result.
    pub(crate) fn finish_remote_choice(
        &mut self,
        generation: u64,
        account_id: &drivesync_engine::AccountId,
        result: RemoteFolderPickerResult,
    ) {
        if !self.remote_response_is_current(generation, account_id) {
            return;
        }
        self.busy = false;
        if let RemoteFolderPickerResult::Selected(location) = result {
            self.remote_folder = Some(location);
            self.feedback = gettextrs::gettext(
                "Remote folder selected. Nothing is saved until setup is completed.",
            );
        }
    }
    pub(crate) fn remote_response_is_current(
        &self,
        generation: u64,
        account_id: &drivesync_engine::AccountId,
    ) -> bool {
        !self.closed
            && !self.closing
            && self.generation == generation
            && self.account.as_ref().map(|account| &account.id) == Some(account_id)
    }
    /// Existing identity-only registrations must explicitly grant Drive metadata access.
    pub(crate) fn require_remote_authorization(&mut self) {
        self.remote_authorization_required = true;
        self.remote_folder = None;
        self.step = Step::Connection;
        self.feedback = gettextrs::gettext("Authorize Drive access again to browse your folders.");
    }
    pub(crate) fn remote_path(&self) -> Option<String> {
        self.remote_folder.as_ref().map(|location| {
            location
                .path
                .iter()
                .map(|folder| folder.name.as_str())
                .collect::<Vec<_>>()
                .join(" / ")
        })
    }
    pub(crate) fn can_finish(&self) -> bool {
        self.step == Step::Review
            && !self.busy
            && !self.closed
            && !self.closing
            && self.authorized()
            && self.draft.local_uri.is_some()
            && self.remote_folder.is_some()
    }
    pub(crate) fn authorized(&self) -> bool {
        !self.remote_authorization_required
            && self.account.as_ref().is_some_and(|account| {
                account.state == AccountState::Connected
                    && self
                        .provider
                        .as_ref()
                        .is_some_and(|provider| provider.id == account.provider)
            })
    }
    pub(crate) fn back(&mut self) {
        if self.busy {
            return;
        }
        self.step = match self.step {
            Step::Provider => Step::Provider,
            Step::Connection => Step::Provider,
            Step::Folders => Step::Connection,
            Step::Preferences => Step::Folders,
            Step::Review => Step::Preferences,
        };
        self.feedback.clear();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use drivesync_engine::ProviderId;
    #[test]
    fn changing_provider_discards_dependent_choices() {
        let mut state = SetupState::default();
        let provider = crate::services::setup::list_providers().remove(0);
        state.select_provider(provider.clone());
        state.draft.local_uri = Some("file:///tmp/old".into());
        let root = crate::ui::components::remote_folder_picker::MockFolderSource::default().root();
        state.remote_folder = Some(RemoteFolderLocation {
            folder: root.clone(),
            path: vec![root],
        });
        state.account_nickname = "Work".into();
        state.select_provider(provider.clone());
        assert_eq!(state.account_nickname, "Work");
        assert!(state.draft.local_uri.is_some());
        assert!(state.remote_folder.is_some());
        let mut other = provider;
        other.id = ProviderId("fixture-other".into());
        state.select_provider(other);
        assert!(state.draft.local_uri.is_none());
        assert!(state.remote_folder.is_none());
        assert!(state.account_nickname.is_empty());
        assert_eq!(state.generation, 1);
    }
    #[test]
    fn authorization_and_matching_provider_are_required_before_configuration() {
        let provider = crate::services::setup::list_providers().remove(0);
        let mut state = SetupState {
            provider: Some(provider.clone()),
            step: Step::Connection,
            ..Default::default()
        };
        assert!(!state.can_continue());
        state.account = Some(Account {
            id: drivesync_engine::AccountId("fixture".into()),
            provider: provider.id,
            provider_user_id: "subject".into(),
            email: None,
            display_name: None,
            state: AccountState::ReauthorizationRequired,
            created_at: drivesync_engine::Timestamp { unix_millis: 0 },
            updated_at: drivesync_engine::Timestamp { unix_millis: 0 },
        });
        assert!(!state.can_continue());
        state.account.as_mut().unwrap().state = AccountState::Connected;
        assert!(state.can_continue());
        state.step = Step::Folders;
        assert!(!state.can_continue());
        state.draft.local_uri = Some("file:///tmp/fixture".into());
        assert!(!state.can_continue());
        let root = crate::ui::components::remote_folder_picker::MockFolderSource::default().root();
        state.remote_folder = Some(RemoteFolderLocation {
            folder: root.clone(),
            path: vec![root],
        });
        assert!(state.can_continue());
        state.step = Step::Review;
        assert!(state.can_finish());
        state.busy = true;
        assert!(!state.can_finish());
        state.busy = false;
        state.closed = true;
        assert!(!state.can_continue());
        assert!(!state.can_finish());
    }
    #[test]
    fn busy_operations_block_navigation_and_back_keeps_choices() {
        let mut state = SetupState {
            step: Step::Review,
            busy: true,
            ..Default::default()
        };
        state.back();
        assert_eq!(state.step, Step::Review);
        assert!(!state.can_continue());
        state.busy = false;
        state.draft.local_uri = Some("file:///tmp/choice".into());
        state.back();
        assert_eq!(state.step, Step::Preferences);
        assert!(state.draft.local_uri.is_some());
    }
}

#[cfg(test)]
mod remote_choice_tests {
    use super::*;
    #[test]
    fn cancellation_and_stale_responses_preserve_the_current_selection() {
        let provider = crate::services::setup::list_providers().remove(0);
        let account = Account {
            id: drivesync_engine::AccountId("fixture".into()),
            provider: provider.id.clone(),
            provider_user_id: "subject".into(),
            email: None,
            display_name: None,
            state: AccountState::Connected,
            created_at: drivesync_engine::Timestamp { unix_millis: 0 },
            updated_at: drivesync_engine::Timestamp { unix_millis: 0 },
        };
        let root = crate::ui::components::remote_folder_picker::MockFolderSource::default().root();
        let selected = RemoteFolderLocation {
            folder: root.clone(),
            path: vec![root],
        };
        let mut state = SetupState {
            provider: Some(provider),
            account: Some(account.clone()),
            generation: 3,
            busy: true,
            ..Default::default()
        };
        state.finish_remote_choice(
            3,
            &account.id,
            RemoteFolderPickerResult::Selected(selected.clone()),
        );
        assert!(!state.busy);
        assert_eq!(state.remote_folder, Some(selected.clone()));
        state.require_remote_authorization();
        assert!(!state.can_continue());
        assert!(!state.authorized());
        assert_eq!(state.step, Step::Connection);
        assert!(state.remote_folder.is_none());
        state.remote_authorization_required = false;
        assert!(state.authorized());
        state.remote_folder = Some(selected.clone());
        state.busy = true;
        state.finish_remote_choice(3, &account.id, RemoteFolderPickerResult::Cancelled);
        assert!(!state.busy);
        assert_eq!(state.remote_folder, Some(selected.clone()));
        state.busy = true;
        state.finish_remote_choice(2, &account.id, RemoteFolderPickerResult::Cancelled);
        assert!(state.busy);
        state.finish_remote_choice(
            3,
            &drivesync_engine::AccountId("other-account".into()),
            RemoteFolderPickerResult::Cancelled,
        );
        assert!(state.busy);
        state.closing = true;
        state.finish_remote_choice(3, &account.id, RemoteFolderPickerResult::Cancelled);
        assert!(state.busy);
        assert_eq!(state.remote_folder, Some(selected));
    }
}
