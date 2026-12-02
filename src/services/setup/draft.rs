//! Window-local choices and cleanup of legacy draft files.
use adw::gtk::{gio, glib};
use drivesync_engine::AccountId;
use gio::prelude::*;
/// Current-window choices, containing no credentials or completion flag.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SetupDraft {
    pub local_uri: Option<String>,
}
#[cfg(test)]
impl SetupDraft {
    pub(super) fn encode(&self) -> glib::GString {
        let file = glib::KeyFile::new();
        if let Some(uri) = &self.local_uri {
            file.set_string("Setup", "local-uri", uri);
        }
        file.to_data()
    }
    pub(super) fn decode(data: &str) -> Result<Self, glib::Error> {
        let file = glib::KeyFile::new();
        file.load_from_data(data, glib::KeyFileFlags::NONE)?;
        Ok(Self {
            local_uri: file.string("Setup", "local-uri").ok().map(|v| v.into()),
        })
    }
}
pub(super) fn draft_file(id: &AccountId) -> gio::File {
    // Encode every byte so even untrusted identifiers cannot escape this directory.
    let name: String = id.0.bytes().map(|byte| format!("{byte:02x}")).collect();
    gio::File::for_path(
        glib::user_config_dir()
            .join("drivesync")
            .join("setup")
            .join(format!("{name}.ini")),
    )
}
/// Reads an existing draft. Missing files are normal; malformed files are errors.
#[cfg(test)]
pub(crate) async fn load_draft(id: &AccountId) -> Result<SetupDraft, glib::Error> {
    match draft_file(id).load_contents_future().await {
        Ok((bytes, _)) => {
            let text = std::str::from_utf8(&bytes).map_err(|_| {
                glib::Error::new(gio::IOErrorEnum::InvalidData, "Invalid setup draft")
            })?;
            SetupDraft::decode(text)
        }
        Err(error) if error.matches(gio::IOErrorEnum::NotFound) => Ok(SetupDraft::default()),
        Err(error) => Err(error),
    }
}
/// Creates legacy fixtures; production setup never writes incomplete choices.
#[cfg(test)]
pub(crate) async fn save_draft(id: &AccountId, draft: &SetupDraft) -> Result<(), glib::Error> {
    let file = draft_file(id);
    if let Some(parent) = file.parent().and_then(|parent| parent.path()) {
        gio::spawn_blocking(move || std::fs::create_dir_all(parent))
            .await
            .map_err(|_| {
                glib::Error::new(gio::IOErrorEnum::Failed, "Could not prepare setup storage")
            })?
            .map_err(|_| {
                glib::Error::new(gio::IOErrorEnum::Failed, "Could not prepare setup storage")
            })?;
    }
    file.replace_contents_future(
        draft.encode().as_bytes().to_vec(),
        None,
        false,
        gio::FileCreateFlags::PRIVATE,
    )
    .await
    .map(|_| ())
    .map_err(|(_, error)| error)
}
/// Removes only this account's setup draft, without traversing user directories.
pub(crate) async fn discard_draft(account_id: &AccountId) -> bool {
    match draft_file(account_id)
        .delete_future(glib::Priority::DEFAULT)
        .await
    {
        Ok(()) => true,
        Err(error) => error.matches(gio::IOErrorEnum::NotFound),
    }
}
