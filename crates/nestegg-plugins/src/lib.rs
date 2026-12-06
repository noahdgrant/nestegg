//! Plugin host: loads plugins from the config folder, runs each in its own
//! sandboxed QuickJS runtime, and delivers events to them.
//!
//! Plugins have no file, network or process access. They reach the book only
//! through `nestegg.query` (views only), `nestegg.action` (actions listed in
//! their manifest) and `nestegg.db` (their own undoable documents).

mod defaults;
mod host;
mod manifest;

pub use defaults::{install_defaults, DEFAULT_PLUGINS};
pub use host::{check_page_scripts, Host, LoadedPlugin, PluginProblem, Outcome};
pub use manifest::{Manifest, Permissions, EVENTS, KINDS};

use thiserror::Error;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, Error)]
pub enum Error {
    #[error(transparent)]
    Core(#[from] nestegg_core::Error),
    #[error("{0}")]
    Plugin(String),
    #[error("javascript engine: {0}")]
    Js(#[from] rquickjs::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}

