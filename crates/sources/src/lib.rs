#![forbid(unsafe_code)]

#[cfg(windows)]
mod child;
pub mod claude;
pub mod codex;
pub mod github;
pub mod gitlab;
#[cfg(windows)]
mod programs;
mod unreadable;

#[cfg(windows)]
pub use child::{ProcessTree, end_children_with, stop_children};
pub use unreadable::why_unreadable;
