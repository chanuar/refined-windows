#![forbid(unsafe_code)]

#[cfg(windows)]
mod child;
pub mod claude;
pub mod codex;
pub mod github;
