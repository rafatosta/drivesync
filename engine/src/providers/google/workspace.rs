//! HTML representation of a Google Workspace link.
use crate::models::RemoteId;

pub(crate) fn link_bytes(id: &RemoteId) -> Vec<u8> {
    let encoded: String =
        id.0.bytes()
            .map(|b| {
                if b.is_ascii_alphanumeric() || b"-_".contains(&b) {
                    (b as char).to_string()
                } else {
                    format!("%{b:02X}")
                }
            })
            .collect();
    // Percent-encoding limits the ID to characters safe in both quoted HTML attributes.
    let url = format!("https://drive.google.com/open?id={encoded}");
    format!(
        "<!doctype html>\n<html lang=\"en\">\n<meta charset=\"utf-8\">\n<meta name=\"referrer\" content=\"no-referrer\">\n<title>Google Drive</title>\n<meta http-equiv=\"refresh\" content=\"0;url={url}\">\n<a href=\"{url}\">Open in Google Drive</a>\n</html>\n"
    )
    .into_bytes()
}
