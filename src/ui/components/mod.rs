//! Shared presentation components with private widget implementations.
pub(crate) mod connection;
pub(crate) mod main_menu;
pub(crate) mod synchronization_options;
mod widgets;
pub(crate) use widgets::{content, row, scroll, svg_icon};
pub(crate) mod confirmation;

pub(crate) mod folder_shortcuts;

pub(crate) mod google_setup_guide;
pub(crate) mod remote_folder_picker;
