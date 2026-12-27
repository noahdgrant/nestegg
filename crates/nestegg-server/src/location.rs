//! Where the book is kept. settings.json `{"book": "/path/to/book.sqlite"}`
//! picks the file; without it the book is `~/.local/share/nestegg/book.sqlite`.
//! The command line (unless given `--book`), `nestegg serve` and the desktop app
//! all follow the setting, and a running server switches when it changes.
//!
//! Choosing a folder moves the book there (with its backups), or, when the
//! folder already holds a book, switches to that one and leaves the current
//! book where it is.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use nestegg_core::{Book, backup};
use serde::Serialize;

use crate::{backups, paths, settings};

/// The book's file name inside a chosen folder.
pub const FILE_NAME: &str = "book.sqlite";

/// The book the settings point at, or the default one.
pub fn book_path(config_dir: &Path) -> Result<PathBuf> {
    match settings::book(config_dir)? {
        Some(p) => Ok(p),
        None => paths::default_book(),
    }
}

/// Where the book is, for showing people.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Location {
    pub book: PathBuf,
    pub folder: PathBuf,
    pub backups: PathBuf,
    pub default_folder: PathBuf,
}

pub fn describe(book: &Path) -> Result<Location> {
    let default_book = paths::default_book()?;
    Ok(Location {
        book: book.to_path_buf(),
        folder: book.parent().map(Path::to_path_buf).unwrap_or_default(),
        backups: backup::dir_for(book),
        default_folder: default_book
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default(),
    })
}

/// What choosing `folder` would do.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "plan", rename_all = "snake_case")]
pub enum Plan {
    /// It's where the book already is.
    Same { book: PathBuf },
    /// Copy the book (and its backups) there, then remove the old one.
    Move { from: PathBuf, to: PathBuf },
    /// The folder already holds a book: use that one instead.
    Open { book: PathBuf },
}

/// Work out what choosing `folder` means for the book at `current`. The folder
/// must be a full path; it need not exist yet.
pub fn plan(current: &Path, folder: &str) -> Result<Plan> {
    let folder = folder.trim();
    if folder.is_empty() {
        bail!("choose a folder");
    }
    let folder = expand_home(folder)?;
    if !folder.is_absolute() {
        bail!(
            "{} is not a full path; start it at the top of the disk, such as {}",
            folder.display(),
            paths::home()?.join("Documents").display()
        );
    }
    if folder.is_file() {
        bail!("{} is a file; choose a folder", folder.display());
    }
    let to = folder.join(FILE_NAME);
    if same_file(&to, current) {
        return Ok(Plan::Same { book: to });
    }
    if to.exists() {
        return Ok(Plan::Open { book: to });
    }
    Ok(Plan::Move {
        from: current.to_path_buf(),
        to,
    })
}

/// What was done, for telling people.
#[derive(Debug, Clone, Serialize, Default)]
pub struct Outcome {
    pub book: PathBuf,
    /// Files that couldn't be removed from the old place (on Windows, another
    /// program may have the old book open).
    pub left_behind: Vec<PathBuf>,
    pub backups_moved: bool,
}

/// The open book, and how to put another in its place: the server's plugin
/// host, or a plain book on the command line.
pub trait Holder {
    /// Write a complete copy of the open book to `dest`, which must not exist.
    fn copy_to(&self, dest: &Path) -> Result<()>;
    /// Use `new` from now on, closing the current book. When it fails, the
    /// current book stays in use.
    fn replace(&mut self, new: Book) -> Result<()>;
}

impl Holder for Book {
    fn copy_to(&self, dest: &Path) -> Result<()> {
        Ok(backup::write_to(self, dest)?)
    }
    fn replace(&mut self, new: Book) -> Result<()> {
        *self = new;
        Ok(())
    }
}

/// Carry out a plan. When opening the new book fails, nothing has changed.
/// The settings are written once the new book is in use, and the old book is
/// removed last.
pub fn carry_out(plan: &Plan, holder: &mut impl Holder, config_dir: &Path) -> Result<Outcome> {
    match plan {
        Plan::Same { book } => Ok(Outcome {
            book: book.clone(),
            ..Default::default()
        }),
        Plan::Open { book: to } => {
            let new = backups::open_book(to, config_dir, backups::When::Daily)
                .with_context(|| format!("{} isn't a book Nestegg can open", to.display()))?;
            holder.replace(new)?;
            settings::set_book(config_dir, to)?;
            Ok(Outcome {
                book: to.clone(),
                ..Default::default()
            })
        }
        Plan::Move { from, to } => {
            holder
                .copy_to(to)
                .with_context(|| format!("copying the book to {}", to.display()))?;
            let mut out = Outcome {
                book: to.clone(),
                ..Default::default()
            };
            // Backups first, so opening the copy doesn't take a needless one.
            let (old_backups, new_backups) = (backup::dir_for(from), backup::dir_for(to));
            out.backups_moved = move_dir(&old_backups, &new_backups, &mut out.left_behind);
            let opened = backups::open_book(to, config_dir, backups::When::Daily)
                .and_then(|new| holder.replace(new));
            if let Err(e) = opened {
                let _ = std::fs::remove_file(to);
                if out.backups_moved {
                    move_dir(&new_backups, &old_backups, &mut Vec::new());
                }
                return Err(e.context(format!(
                    "the copy at {} didn't open; the book stays where it was",
                    to.display()
                )));
            }
            settings::set_book(config_dir, to)?;
            let errors = crate::page_errors::log_path(from);
            if errors.exists() && !crate::page_errors::log_path(to).exists() {
                move_file(
                    &errors,
                    &crate::page_errors::log_path(to),
                    &mut out.left_behind,
                );
            }
            for f in [
                from.to_path_buf(),
                with_suffix(from, "-wal"),
                with_suffix(from, "-shm"),
            ] {
                if f.exists() && std::fs::remove_file(&f).is_err() {
                    out.left_behind.push(f);
                }
            }
            Ok(out)
        }
    }
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

/// `~/Documents` -> the home folder's Documents.
fn expand_home(folder: &str) -> Result<PathBuf> {
    if folder == "~" {
        return paths::home();
    }
    if let Some(rest) = folder
        .strip_prefix("~/")
        .or_else(|| folder.strip_prefix("~\\"))
    {
        return Ok(paths::home()?.join(rest));
    }
    Ok(PathBuf::from(folder))
}

pub(crate) fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

/// Move the backups folder's files; false when there was nothing to move.
fn move_dir(from: &Path, to: &Path, left: &mut Vec<PathBuf>) -> bool {
    let Ok(entries) = std::fs::read_dir(from) else {
        return false;
    };
    if std::fs::create_dir_all(to).is_err() {
        left.push(from.to_path_buf());
        return false;
    }
    let mut moved = false;
    for e in entries.flatten() {
        let src = e.path();
        if src.is_file() {
            let dest = to.join(e.file_name());
            if !dest.exists() {
                moved |= move_file(&src, &dest, left);
            }
        }
    }
    let _ = std::fs::remove_dir(from);
    moved
}

/// Rename, or copy and delete when the folders are on different disks.
fn move_file(from: &Path, to: &Path, left: &mut Vec<PathBuf>) -> bool {
    if std::fs::rename(from, to).is_ok() {
        return true;
    }
    if std::fs::copy(from, to).is_err() {
        left.push(from.to_path_buf());
        return false;
    }
    if std::fs::remove_file(from).is_err() {
        left.push(from.to_path_buf());
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use nestegg_core::{Action, Ctx};

    fn temp(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("nestegg-location-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn accounts(book: &Book) -> usize {
        book.query("SELECT COUNT(*) AS n FROM v_accounts")
            .unwrap()
            .rows[0]["n"]
            .as_u64()
            .unwrap() as usize
    }

    #[test]
    fn moving_copies_the_book_and_backups_then_removes_the_old_ones() {
        let d = temp("move");
        let config = d.join("config");
        let from = d.join("old/book.sqlite");
        let mut book = backups::open_book(&from, &config, backups::When::Starting).unwrap();
        let a: Action = serde_json::from_value(
            serde_json::json!({"action": "account.create", "name": "Chequing", "kind": "asset"}),
        )
        .unwrap();
        book.apply(&Ctx::user(), a).unwrap();
        backup::take(&book, &backup::dir_for(&from), None).unwrap();
        let n = accounts(&book);

        let p = plan(&from, d.join("new").to_str().unwrap()).unwrap();
        let to = d.join("new/book.sqlite");
        assert_eq!(
            p,
            Plan::Move {
                from: from.clone(),
                to: to.clone()
            }
        );
        let out = carry_out(&p, &mut book, &config).unwrap();
        assert_eq!(accounts(&book), n);
        assert!(out.backups_moved);
        assert!(out.left_behind.is_empty(), "{:?}", out.left_behind);
        assert!(!from.exists());
        assert_eq!(backup::list(&backup::dir_for(&to)).unwrap().len(), 1);
        assert_eq!(settings::book(&config).unwrap(), Some(to.clone()));
        assert_eq!(book_path(&config).unwrap(), to);
        assert_eq!(
            plan(&to, d.join("new").to_str().unwrap()).unwrap(),
            Plan::Same { book: to }
        );
    }

    #[test]
    fn a_folder_with_a_book_in_it_is_opened_and_the_current_book_kept() {
        let d = temp("open");
        let config = d.join("config");
        let current = d.join("a/book.sqlite");
        let other = d.join("b/book.sqlite");
        let mut book = backups::open_book(&current, &config, backups::When::Starting).unwrap();
        drop(backups::open_book(&other, &config, backups::When::Starting).unwrap());
        let p = plan(&current, d.join("b").to_str().unwrap()).unwrap();
        assert_eq!(
            p,
            Plan::Open {
                book: other.clone()
            }
        );
        carry_out(&p, &mut book, &config).unwrap();
        assert!(current.exists());
        assert_eq!(book_path(&config).unwrap(), other);
    }

    #[test]
    fn a_failed_switch_leaves_everything_as_it_was() {
        let d = temp("fail");
        let config = d.join("config");
        let from = d.join("old/book.sqlite");
        struct Refuses(Book);
        impl Holder for Refuses {
            fn copy_to(&self, dest: &Path) -> Result<()> {
                Holder::copy_to(&self.0, dest)
            }
            fn replace(&mut self, _: Book) -> Result<()> {
                bail!("no")
            }
        }
        let mut holder =
            Refuses(backups::open_book(&from, &config, backups::When::Starting).unwrap());
        let p = plan(&from, d.join("new").to_str().unwrap()).unwrap();
        let err = carry_out(&p, &mut holder, &config).unwrap_err();
        assert!(format!("{err:#}").contains("stays where it was"), "{err:#}");
        assert!(from.exists());
        assert!(!d.join("new/book.sqlite").exists());
        assert_eq!(settings::book(&config).unwrap(), None);
    }

    // Windows keeps a file that a program has open, so it is never replaced there.
    #[cfg(unix)]
    #[test]
    fn a_book_that_was_replaced_is_not_moved_and_its_replacement_is_kept() {
        let d = temp("replaced");
        let config = d.join("config");
        let from = d.join("old/book.sqlite");
        let mut book = backups::open_book(&from, &config, backups::When::Starting).unwrap();
        let theirs = d.join("theirs.sqlite");
        std::fs::copy(&from, &theirs).unwrap();
        let bytes = std::fs::read(&theirs).unwrap();
        std::fs::rename(&theirs, &from).unwrap();

        let p = plan(&from, d.join("new").to_str().unwrap()).unwrap();
        let err = carry_out(&p, &mut book, &config).unwrap_err();
        assert!(
            format!("{err:#}").contains("was moved, replaced"),
            "{err:#}"
        );
        assert_eq!(std::fs::read(&from).unwrap(), bytes);
        assert!(!d.join("new/book.sqlite").exists());
    }

    #[test]
    fn folders_must_be_full_paths() {
        let current = PathBuf::from("/tmp/x/book.sqlite");
        assert!(plan(&current, "Documents").is_err());
        assert!(plan(&current, "  ").is_err());
    }
}
