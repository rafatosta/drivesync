//! HTML representation of a Google Workspace link.
use super::semantics::ContentDigest;
use crate::models::{Checksum, Evidence, RemoteId};

pub(crate) fn link_name(name: &str) -> String {
    format!("{name}.html")
}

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

/// Checks the locally observed HTML representation against the canonical link bytes.
pub(crate) fn matches_link(
    id: &RemoteId,
    size: &Evidence<u64>,
    checksum: &Evidence<Checksum>,
) -> bool {
    let bytes = link_bytes(id);
    if *size != Evidence::Known(bytes.len() as u64) {
        return false;
    }
    let mut digest = ContentDigest::start();
    digest.update(&bytes);
    *checksum == Evidence::Known(digest.finish())
}
