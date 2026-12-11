//! Provider-owned native-document types, inert references and safe browser destinations.
use crate::models::RemoteId;

/// DriveSync extensions deliberately do not claim compatibility with Google's pointer files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NativeReferenceType {
    pub extension: &'static str,
    pub local_mime: &'static str,
    pub icon: &'static str,
}

pub fn reference_type(mime: &str) -> Option<NativeReferenceType> {
    let (extension, local_mime, icon) = match mime {
        "application/vnd.google-apps.document" => (
            "dsgdoc",
            "application/x-drivesync-google-document",
            "com.rtosta.DriveSync-document",
        ),
        "application/vnd.google-apps.spreadsheet" => (
            "dsgsheet",
            "application/x-drivesync-google-spreadsheet",
            "com.rtosta.DriveSync-spreadsheet",
        ),
        "application/vnd.google-apps.presentation" => (
            "dsgslides",
            "application/x-drivesync-google-presentation",
            "com.rtosta.DriveSync-presentation",
        ),
        "application/vnd.google-apps.form" => (
            "dsgform",
            "application/x-drivesync-google-form",
            "com.rtosta.DriveSync-form",
        ),
        "application/vnd.google-apps.drawing" => (
            "dsgdraw",
            "application/x-drivesync-google-drawing",
            "com.rtosta.DriveSync-drawing",
        ),
        _ => return None,
    };
    Some(NativeReferenceType {
        extension,
        local_mime,
        icon,
    })
}

pub(crate) fn link_name(name: &str, mime: &str) -> Option<String> {
    Some(format!("{name}.{}", reference_type(mime)?.extension))
}

/// Remove exactly the managed suffix; logical extensions remain the user's choice.
pub(crate) fn logical_name<'a>(name: &'a str, mime: &str) -> Option<&'a str> {
    let name = name.strip_suffix(&format!(".{}", reference_type(mime)?.extension))?;
    crate::projections::valid_name(name).then_some(name)
}

pub(crate) fn reference(
    identity: &crate::models::FileIdentity,
    mime: &str,
) -> Option<crate::placeholder::Placeholder> {
    reference_type(mime)?;
    crate::placeholder::Placeholder::new(
        crate::placeholder::PlaceholderIdentity {
            account_id: identity.account_id.clone(),
            provider_id: crate::ProviderId("google".into()),
            sync_root_id: identity.sync_root_id.clone(),
            item_id: identity.item_id.clone()?,
            remote_id: identity.remote_id.clone()?,
        },
        crate::placeholder::ContentSource::OpenRemote {
            mime_type: mime.into(),
        },
    )
    .ok()
}

/// Construct a fixed official HTTPS origin; no URL or command is accepted from a descriptor.
pub(crate) fn open_url(id: &RemoteId, mime: &str) -> Option<String> {
    reference_type(mime)?;
    if id.0.is_empty()
        || id.0.len() > 2048
        || !id
            .0
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    {
        return None;
    }
    Some(format!("https://drive.google.com/open?id={}", id.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_urls_have_fixed_https_origin_and_no_untrusted_url_components() {
        for id in [
            "",
            "../file",
            "a/b",
            "https://evil.example",
            "user@drive.google.com",
            "a?b",
            "a#b",
            "a%2fb",
            "a\nb",
            "document;command",
        ] {
            assert!(
                open_url(&RemoteId(id.into()), "application/vnd.google-apps.document").is_none(),
                "{id:?}"
            );
        }
        assert_eq!(
            open_url(
                &RemoteId("Ab_09-z".into()),
                "application/vnd.google-apps.document"
            )
            .as_deref(),
            Some("https://drive.google.com/open?id=Ab_09-z")
        );
        assert!(open_url(&RemoteId("id".into()), "text/html").is_none());
        assert!(reference_type("application/vnd.google-apps.vid").is_none());
    }
}
