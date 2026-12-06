//! Plugin host: loads plugins from the config folder, runs each in its own
//! sandboxed QuickJS runtime, and delivers events to them.
//!
//! Plugins have no file, network or process access. They reach the book only
//! through `nestegg.query` (views only), `nestegg.action` (actions listed in
//! their manifest) and `nestegg.db` (their own undoable documents).

mod defaults;
mod host;
mod manifest;

pub use defaults::{DEFAULT_PLUGINS, install_defaults};
pub use host::{Host, LoadedPlugin, Outcome, PluginProblem, check_page_scripts};
pub use manifest::{EVENTS, KINDS, Manifest, Permissions};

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
