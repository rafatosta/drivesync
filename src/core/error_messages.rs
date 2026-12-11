//! User-facing error text, without exposing engine implementation diagnostics.
use drivesync_engine::{AccountsError, EngineError, EngineErrorKind};
pub(crate) fn engine_error(error: &EngineError) -> String {
    gettextrs::gettext(match error.kind {
        EngineErrorKind::AuthorizationUnavailable | EngineErrorKind::InvalidConfiguration => {
            "Create personal Google credentials or import your Desktop OAuth JSON to continue."
        }
        EngineErrorKind::InvalidOAuthCredentials => "Select a valid Google Desktop OAuth JSON containing a client ID and client secret.",
        EngineErrorKind::OAuthAccountMismatch => "These personal credentials belong to another Google account. Create credentials with the account you want to add, import another JSON, or choose the correct account.",
        EngineErrorKind::Cancelled => "Sign-in was cancelled.",
        EngineErrorKind::TimedOut => "Sign-in expired. Please try again.",
        EngineErrorKind::AuthorizationDenied => {
            "Google authorization was not completed. Use the account that created these personal credentials, or import another JSON."
        }
        EngineErrorKind::ProviderUnavailable => {
            "Google could not be reached. Check your connection and try again."
        }
        EngineErrorKind::Accounts(AccountsError::AuthorizationFailed | AccountsError::CredentialMissing) => {
            "Import personal Google credentials and authorize this account again. Your files and synchronization settings have been kept."
        }
        EngineErrorKind::Accounts(AccountsError::AccountInUse) => {
            "Finish or cancel the pending sign-in before disconnecting."
        }
        EngineErrorKind::Accounts(AccountsError::IdentityMismatch) => {
            "Sign in with the Google account selected in DriveSync."
        }
        EngineErrorKind::Accounts(AccountsError::SecureStorageUnavailable) => {
            "Secure credential storage is unavailable. Unlock your keyring and try again."
        }
        EngineErrorKind::Accounts(AccountsError::StorageUnavailable) => {
            "Saved accounts could not be accessed. Your data has been kept."
        }
        EngineErrorKind::Accounts(AccountsError::InvalidRequest) => {
            "The account name could not be saved. Check the value and try again."
        }
        EngineErrorKind::Synchronization(kind) => match kind {
            drivesync_engine::SynchronizationErrorKind::MaterializationFailed => "The file could not be downloaded. Its recoverable representation has been preserved. Try again after checking synchronization issues.",
            drivesync_engine::SynchronizationErrorKind::InvalidConfiguration => {
                "The synchronization folder configuration is invalid."
            }
            drivesync_engine::SynchronizationErrorKind::AccountUnavailable => {
                "Authorize your account before preparing synchronization."
            }
            drivesync_engine::SynchronizationErrorKind::UnsupportedProvider => {
                "Synchronization is not supported for this provider."
            }
            drivesync_engine::SynchronizationErrorKind::InventoryUnavailable => {
                "Synchronization records could not be accessed. Your files have been kept."
            }
            drivesync_engine::SynchronizationErrorKind::LocalRootUnavailable => {
                "The selected folder is unavailable. Choose another folder."
            }
            drivesync_engine::SynchronizationErrorKind::LocalRootIdentityChanged => {
                "The folder is accessible, but DriveSync could not verify that it is the original synchronization folder."
            }
            drivesync_engine::SynchronizationErrorKind::RootInUse => {
                "Choose a local folder separate from other active accounts."
            }
            drivesync_engine::SynchronizationErrorKind::AlreadyRunning => {
                "Stop synchronization before changing its folders."
            }
            _ => "Synchronization is unavailable. Prepare the account and try again.",
        },
        EngineErrorKind::RemoteFolder(
            drivesync_engine::RemoteFolderErrorKind::AuthorizationRequired,
        ) => "Authorize Drive access again to browse your folders.",
        EngineErrorKind::RemoteFolder(
            drivesync_engine::RemoteFolderErrorKind::ApiDisabled,
        ) => "Google Drive API is disabled in the project used by these credentials. Open Google Cloud Console, select that project, enable Google Drive API, wait a few minutes and try again. You do not need to recreate your credentials.",
        EngineErrorKind::RemoteFolder(
            drivesync_engine::RemoteFolderErrorKind::PermissionDenied,
        ) => "You do not have permission to access this folder.",
        EngineErrorKind::RemoteFolder(drivesync_engine::RemoteFolderErrorKind::NotFound) => {
            "Folder not found."
        }
        EngineErrorKind::RemoteFolder(_) => "Unable to load folders. Try again.",
        _ => "The account request could not be completed. Please try again.",
    })
}
