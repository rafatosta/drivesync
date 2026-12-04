//! Setup directory access checks without changing files or grants.
use adw::gtk::{gio, glib};
use gio::prelude::*;
/// Checks directory type and advertised write permission through GIO without
/// modifying files. This does not prove durable portal access or sync readiness.
pub(crate) async fn check_local_folder(uri: &str) -> Result<(), glib::Error> {
    let file = gio::File::for_uri(uri);
    if file.path().is_none() {
        return Err(glib::Error::new(
            gio::IOErrorEnum::NotSupported,
            "A local folder is required",
        ));
    }
    let info = file
        .query_info_future(
            "standard::type,access::can-write",
            gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
            glib::Priority::DEFAULT,
        )
        .await?;
    if info.file_type() != gio::FileType::Directory {
        return Err(glib::Error::new(
            gio::IOErrorEnum::NotDirectory,
            "The selected location is not a folder",
        ));
    }
    if !info.has_attribute("access::can-write") || !info.boolean("access::can-write") {
        return Err(glib::Error::new(
            gio::IOErrorEnum::PermissionDenied,
            "The selected folder is not writable",
        ));
    }
    Ok(())
}
