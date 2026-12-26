#![forbid(unsafe_code)]

#[cfg(windows)]
mod child;
pub mod claude;
pub mod codex;
pub mod github;

#[cfg(windows)]
pub use child::{ProcessTree, end_children_with, stop_children};
