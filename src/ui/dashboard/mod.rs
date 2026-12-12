//! Main application destinations and startup presentation.
mod components;
mod navigation;
mod pages;
mod presentation;
pub(crate) mod restoration;
pub(crate) mod window;
pub(crate) use navigation::build;
#[cfg(test)]
pub(crate) use navigation::fixture;
mod subscription;

#[cfg(test)]
pub(crate) mod screenshots;
