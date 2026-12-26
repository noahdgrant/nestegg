//! Where the book and the config folder live unless told otherwise. The
//! command line and the desktop app both use these, so they share one book.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::location;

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

/// Whether a run writes its guide into `config_dir`. The usual folder's guide
/// is about the usual book, so a run on a book that was named leaves it alone.
pub fn keeps_guide(config_dir: &Path, book_named: bool) -> bool {
    !(book_named && default_config_dir().is_ok_and(|usual| location::same_file(&usual, config_dir)))
}

/// The book and config folder the desktop app runs on, once `NESTEGG_BOOK` and
/// `NESTEGG_CONFIG` are taken into account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chosen {
    pub book: PathBuf,
    pub config_dir: PathBuf,
    /// The book was named, not taken from settings.json. A server then stays
    /// on it and never moves it.
    pub book_named: bool,
    /// The config folder was named.
    pub config_named: bool,
}

impl Chosen {
    /// What was named wins; the rest is the default, and the book follows the
    /// config folder's settings.json.
    fn resolve(book: Option<PathBuf>, config: Option<PathBuf>) -> Result<Chosen> {
        let config_named = config.is_some();
        let config_dir = match config {
            Some(dir) => dir,
            None => default_config_dir()?,
        };
        let book_named = book.is_some();
        let book = match book {
            Some(book) => book,
            None => location::book_path(&config_dir)?,
        };
        Ok(Chosen {
            book,
            config_dir,
            book_named,
            config_named,
        })
    }

    /// Like `resolve`, from the two environment variables as `get` reads
    /// them. A variable that is set but empty is an error, as it is on the
    /// command line, so a script whose path came out empty never gets the
    /// person's own book.
    pub fn from_env(get: impl Fn(&str) -> Option<OsString>) -> Result<Chosen> {
        let var = |name: &str| -> Result<Option<PathBuf>> {
            match get(name) {
                None => Ok(None),
                Some(v) if v.is_empty() => {
                    bail!("{name} is set but empty; give it a path or unset it")
                }
                Some(v) => Ok(Some(PathBuf::from(v))),
            }
        };
        Chosen::resolve(var("NESTEGG_BOOK")?, var("NESTEGG_CONFIG")?)
    }

    /// Words for a window title when this is not the usual setup.
    pub fn notice(&self) -> Option<String> {
        match (self.book_named, self.config_named) {
            (false, false) => None,
            (true, _) => Some(format!(
                "NOT YOUR USUAL BOOK ({}), set by NESTEGG_BOOK",
                self.book.display()
            )),
            (false, true) => Some(format!(
                "NOT YOUR USUAL SETTINGS ({}), set by NESTEGG_CONFIG",
                self.config_dir.display()
            )),
        }
    }
}
