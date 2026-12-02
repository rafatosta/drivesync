//! Lifetime of dashboard subscriptions on the GTK context.
use std::cell::RefCell;

/// Aborts a detached GLib future when its last UI owner is destroyed, even before realization.
#[derive(Default)]
pub(in crate::ui::dashboard) struct SubscriptionTask(RefCell<Option<gtk::glib::JoinHandle<()>>>);
impl SubscriptionTask {
    pub(super) fn abort(&self) {
        if let Some(task) = self.0.borrow_mut().take() {
            task.abort();
        }
    }
    pub(in crate::ui::dashboard) fn set(&self, task: gtk::glib::JoinHandle<()>) {
        self.abort();
        *self.0.borrow_mut() = Some(task);
    }
}
impl Drop for SubscriptionTask {
    fn drop(&mut self) {
        if let Some(task) = self.0.get_mut().take() {
            task.abort();
        }
    }
}
