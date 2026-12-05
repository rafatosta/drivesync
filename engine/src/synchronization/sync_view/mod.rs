//! Presentation-ready synchronization views. Each publication is an immutable sample.
//!
//! A subscription first yields the latest value and then coalesces changes. The application
//! can await it on its own executor.
//!
//! ```no_run
//! use drivesync_engine::{AccountId, Engine};
//! use drivesync_engine::sync_view::Summary;
//!
//! async fn follow(engine: &Engine, id: &AccountId) {
//!     let Some(mut subscription) = engine.subscribe_account_synchronization_view(id) else { return };
//!     let mut view = subscription.current();
//!     loop {
//!         if let Some(action) = view.featured() {
//!             let stage = action.current_step().map(|step| step.kind.key());
//!             let label = action.item.as_ref().and_then(|item| item.display_name.as_deref());
//!             let _presentation = (action.kind.key(), label, stage, &view.state.attention);
//!         }
//!         if view.state.summary == Summary::Stopped { break; }
//!         let Some(next) = subscription.changed().await else { break };
//!         view = next;
//!     }
//! }
//! ```
mod global;
mod models;
pub(crate) use global::{compose, inactive};
pub use models::*;
mod projection;
mod semantics;
pub(crate) use projection::project_root;

mod items;
pub(crate) use items::{aggregate_folders, project_items};
pub use items::{ItemCatalog, ItemReason, ItemState, ItemView};
