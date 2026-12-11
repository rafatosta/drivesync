//! Window-local setup choices.
/// Current-window choices, containing no credentials or completion flag.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SetupDraft {
    pub local_uri: Option<String>,
}
