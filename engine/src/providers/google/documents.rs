//! Provider-owned representation capabilities for Google Workspace documents.
//!
//! Export formats are intersected with the account's `about.exportFormats` response
//! and the item's explicit download permission. Imports listed by `about` concern
//! conversion on upload; they do not establish lossless updates of an existing document.
use super::{GoogleAbout, GoogleFileCapabilities};

/// A conventional, single-file representation advertised by the Drive API.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoogleDocumentExport {
    pub mime_type: String,
    /// Extension without a leading dot, selected by the provider rather than the GUI.
    pub extension: &'static str,
}

/// Native document capabilities; unsupported formats never imply binary download support.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoogleDocumentRepresentations {
    /// Conventional Google reference extension, without a leading dot.
    pub reference_extension: &'static str,
    pub exports: Vec<GoogleDocumentExport>,
}

impl GoogleAbout {
    /// Returns only recognized representations permitted by the item's current capabilities.
    /// Missing export discovery or download permission yields references alone.
    /// Forms have a web reference but no supported `files.export` representation here.
    pub fn document_representations(
        &self,
        mime_type: &str,
        capabilities: Option<&GoogleFileCapabilities>,
    ) -> Option<GoogleDocumentRepresentations> {
        let reference_extension = match mime_type {
            "application/vnd.google-apps.document" => "gdoc",
            "application/vnd.google-apps.spreadsheet" => "gsheet",
            "application/vnd.google-apps.presentation" => "gslides",
            "application/vnd.google-apps.drawing" => "gdraw",
            "application/vnd.google-apps.form" => "gform",
            _ => return None,
        };
        let mut exports = Vec::new();
        if mime_type != "application/vnd.google-apps.form"
            && capabilities.and_then(|c| c.can_download) == Some(true)
        {
            if let Some(formats) = self
                .export_formats
                .as_ref()
                .and_then(|map| map.get(mime_type))
            {
                for mime in formats {
                    if let Some(extension) = export_extension(mime) {
                        if !exports
                            .iter()
                            .any(|format: &GoogleDocumentExport| format.mime_type == *mime)
                        {
                            exports.push(GoogleDocumentExport {
                                mime_type: mime.clone(),
                                extension,
                            });
                        }
                    }
                }
            }
        }
        Some(GoogleDocumentRepresentations {
            reference_extension,
            exports,
        })
    }
}

fn export_extension(mime: &str) -> Option<&'static str> {
    Some(match mime {
        "application/pdf" => "pdf",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => "docx",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => "xlsx",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation" => "pptx",
        "application/vnd.oasis.opendocument.text" => "odt",
        "application/vnd.oasis.opendocument.spreadsheet" => "ods",
        "application/vnd.oasis.opendocument.presentation" => "odp",
        "application/rtf" => "rtf",
        "text/plain" => "txt",
        "text/markdown" => "md",
        "text/csv" => "csv",
        "text/tab-separated-values" => "tsv",
        "image/svg+xml" => "svg",
        "image/png" => "png",
        "image/jpeg" => "jpg",
        // Archives and multi-file HTML exports require separate publication semantics.
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    const DOC: &str = "application/vnd.google-apps.document";
    fn discovery() -> GoogleAbout {
        GoogleAbout {
            export_formats: Some(
                [(
                    DOC.into(),
                    vec![
                        "application/pdf".into(),
                        "text/plain".into(),
                        "application/pdf".into(),
                        "application/zip".into(),
                        "unknown/format".into(),
                    ],
                )]
                .into(),
            ),
            ..Default::default()
        }
    }
    #[test]
    fn formats_require_account_discovery_and_explicit_item_permission() {
        let allowed = GoogleFileCapabilities {
            can_download: Some(true),
            ..Default::default()
        };
        let reps = discovery()
            .document_representations(DOC, Some(&allowed))
            .unwrap();
        assert_eq!(reps.reference_extension, "gdoc");
        assert_eq!(
            reps.exports.iter().map(|f| f.extension).collect::<Vec<_>>(),
            ["pdf", "txt"]
        );
        for capabilities in [
            None,
            Some(GoogleFileCapabilities::default()),
            Some(GoogleFileCapabilities {
                can_download: Some(false),
                ..Default::default()
            }),
        ] {
            assert!(discovery()
                .document_representations(DOC, capabilities.as_ref())
                .unwrap()
                .exports
                .is_empty());
        }
        assert!(GoogleAbout::default()
            .document_representations(DOC, Some(&allowed))
            .unwrap()
            .exports
            .is_empty());
    }
    #[test]
    fn unsupported_objects_and_import_maps_do_not_grant_export() {
        let mut about = discovery();
        about.import_formats = Some([("application/pdf".into(), vec![DOC.into()])].into());
        let allowed = GoogleFileCapabilities {
            can_download: Some(true),
            can_edit: Some(true),
            ..Default::default()
        };
        assert!(about
            .document_representations("application/pdf", Some(&allowed))
            .is_none());
        assert!(about
            .document_representations("application/vnd.google-apps.shortcut", Some(&allowed))
            .is_none());
        assert!(about
            .document_representations("application/vnd.google-apps.vid", Some(&allowed))
            .is_none());
        let form = about
            .document_representations("application/vnd.google-apps.form", Some(&allowed))
            .unwrap();
        assert_eq!(form.reference_extension, "gform");
        assert!(form.exports.is_empty());
    }
}
