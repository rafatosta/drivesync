//! Provider-independent, asynchronous remote folder selection.
#![allow(dead_code, unused_imports)] // The binary exposes a complete source boundary for future adapters.
mod browser;
mod dialog;
mod folder_item;
mod mock;
mod model;
mod navigation;
mod source;
pub(crate) use dialog::RemoteFolderPicker;
pub(crate) use mock::MockFolderSource;
pub(crate) use model::*;
pub(crate) use source::*;

#[cfg(test)]
mod tests;

pub(crate) mod engine_source;
