//! GTK-owned shared application state.
use drivesync_engine::{Engine, GoogleSignInId};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
/// GTK-owned handles, containing no authorization material.
#[derive(Clone, Default)]
pub(crate) struct Context {
    pub initializing: Rc<Cell<bool>>,
    pub engine: Rc<RefCell<Option<Engine>>>,
    pub navigation_generation: Rc<Cell<u64>>,
    pub pending: Rc<RefCell<Option<GoogleSignInId>>>,
    pub desktop: crate::services::desktop_integration::Slot,
}
