//! Automatic backups of the book (see `nestegg_core::backup`).
//!
//! Every open backs the book up before a schema upgrade. Starting the app
//! takes a backup, and so does any other open when the newest backup is a day
//! old, keeping the newest `backups_kept` (settings.json, default 10).

use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result};
use nestegg_core::{Book, backup};

use crate::settings;

/// How old the newest backup may get before a command takes a new one.
const DAILY: Duration = Duration::from_secs(24 * 60 * 60);

/// When to take an automatic backup.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum When {
    /// The app is starting: always.
    Starting,
    /// A command: when the newest backup is more than a day old.
    Daily,
}

/// Open the book, taking an automatic backup if one is due. Messages about
/// backups taken go to stderr.
pub fn open_book(book_path: &Path, config_dir: &Path, when: When) -> Result<Book> {
    let dir = backup::dir_for(book_path);
    let new = !book_path.exists();
    if let Some(parent) = book_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    let (book, upgraded) = backup::open_upgrading(book_path, &dir)
        .with_context(|| format!("opening book {}", book_path.display()))?;
    if let Some(p) = upgraded {
        eprintln!("Backed up the book to {} before upgrading it", p.display());
    }
    let keep = settings::backups_kept(config_dir)?;
    if keep == 0 || new {
        return Ok(book);
    }
    let due = when == When::Starting
        || backup::list(&dir)?
            .last()
            .is_none_or(|newest| newest.age() > DAILY);
    if due {
        backup::take(&book, &dir, None)
            .with_context(|| format!("backing up the book into {}", dir.display()))?;
        backup::prune(&dir, keep)?;
    }
    Ok(book)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(book: &Path) -> usize {
        backup::list(&backup::dir_for(book)).unwrap().len()
    }

    #[test]
    fn backs_up_on_start_and_daily_but_not_a_new_book() {
        let dir = std::env::temp_dir().join(format!("nestegg-autobackup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let book = dir.join("book.sqlite");
        let config = dir.join("config");

        drop(open_book(&book, &config, When::Starting).unwrap());
        assert_eq!(count(&book), 0, "nothing to back up in a new book");

        drop(open_book(&book, &config, When::Starting).unwrap());
        assert_eq!(count(&book), 1);
        drop(open_book(&book, &config, When::Daily).unwrap());
        assert_eq!(count(&book), 1, "the newest backup is less than a day old");

        for _ in 0..3 {
            drop(open_book(&book, &config, When::Starting).unwrap());
        }
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(config.join(settings::FILE), r#"{"backups_kept": 2}"#).unwrap();
        drop(open_book(&book, &config, When::Starting).unwrap());
        assert_eq!(count(&book), 2, "only the newest are kept");

        std::fs::write(config.join(settings::FILE), r#"{"backups_kept": 0}"#).unwrap();
        drop(open_book(&book, &config, When::Starting).unwrap());
        assert_eq!(count(&book), 2, "0 turns automatic backups off");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
