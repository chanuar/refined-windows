#![forbid(unsafe_code)]

#[cfg(windows)]
mod child;
pub mod claude;
mod clones;
pub mod codex;
pub mod github;
pub mod gitlab;
#[cfg(windows)]
mod programs;
mod unreadable;

#[cfg(windows)]
pub use child::{ProcessTree, end_children_with, stop_children};
pub use clones::{find_clones, is_clone_of};
pub use unreadable::why_unreadable;
