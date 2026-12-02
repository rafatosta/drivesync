//! Typed preferences and their existing GKeyFile persistence.
mod models;
mod storage;
pub(crate) use models::{ColorScheme, Preferences};
#[cfg(test)]
mod tests;
