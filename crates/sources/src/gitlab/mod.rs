mod client;
mod error;
#[cfg(windows)]
mod glab_cli;
mod model;
mod parse;
mod query;
mod status;

pub use client::{GitLabClient, Glab, Printed};
pub use error::GitLabError;
#[cfg(windows)]
pub use glab_cli::GlabCli;
pub use model::{GitLabSnapshot, MonthActivity, ProjectActivity};
pub use status::Account;
