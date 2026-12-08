//! Where the book and the config folder live unless told otherwise. The
//! command line and the desktop app both use these, so they share one book.

use std::path::PathBuf;

use anyhow::{Context, Result};

/// The home folder: `HOME`, or `USERPROFILE` on Windows, where `HOME` is
/// usually not set.
pub fn home() -> Result<PathBuf> {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .or_else(|| std::env::var_os("USERPROFILE").filter(|h| !h.is_empty()))
        .map(PathBuf::from)
        .context("neither HOME nor USERPROFILE is set; pass --book and --config")
}

/// `~/.local/share/nestegg/book.sqlite`
pub fn default_book() -> Result<PathBuf> {
    // Joined part by part, so Windows paths use \ throughout.
    Ok(home()?
        .join(".local")
        .join("share")
        .join("nestegg")
        .join("book.sqlite"))
}

/// `~/.config/nestegg`, holding plugins/, layouts/ and settings.json.
pub fn default_config_dir() -> Result<PathBuf> {
    Ok(home()?.join(".config").join("nestegg"))
}
