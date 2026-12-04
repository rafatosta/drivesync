//! Provider-independent, asynchronous remote folder selection.
//!
//! The caller supplies account presentation and a folder source, owns the selected
//! location and decides whether to persist it. The picker itself does not authenticate,
//! mutate remote files or save configuration.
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
