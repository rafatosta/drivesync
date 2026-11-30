//! Independently controlled GTK components and replaceable presentation backend.
// Public component states intentionally precede functional integration of later events.
#![allow(dead_code)]
pub mod backend;
pub mod components;
pub mod controller;
pub mod duplicate_names;
pub mod models;
pub mod public;
pub(super) mod recent_activity;
#[cfg(test)]
mod tests;
