//! Copies of the book file, so a mistake past undo or a damaged file never
//! loses data.
//!
//! A backup is a complete book written with `VACUUM INTO`, so a copy taken
//! while Nestegg runs is consistent. Backups live in a folder next to the
//! book (`backups/`), named by the time they were taken, newest last when
//! sorted by name.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use chrono::{DateTime, Local};
use rusqlite::{Connection, OpenFlags};

use crate::{Book, Error, Result, leftover, schema};

/// The folder that holds a book's backups.
pub fn dir_for(book_path: &Path) -> PathBuf {
    match book_path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.join("backups"),
        _ => PathBuf::from("backups"),
    }
}

/// One kept backup.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Backup {
    pub path: PathBuf,
    /// When the backup was taken (the file's modification time), RFC 3339.
    pub taken: String,
    pub bytes: u64,
    #[serde(skip)]
    modified: SystemTime,
}

impl Backup {
    /// How long ago this backup was taken.
    pub fn age(&self) -> Duration {
        SystemTime::now()
            .duration_since(self.modified)
            .unwrap_or_default()
    }
}

/// Backups in `dir`, oldest first. A missing folder has none.
pub fn list(dir: &Path) -> Result<Vec<Backup>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(io(dir, e)),
    };
    let mut out = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| io(dir, e))?;
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !(name.starts_with("book-") && name.ends_with(".sqlite")) {
            continue;
        }
        let meta = entry.metadata().map_err(|e| io(&path, e))?;
        let modified = meta.modified().map_err(|e| io(&path, e))?;
        out.push(Backup {
            taken: DateTime::<Local>::from(modified).to_rfc3339(),
            bytes: meta.len(),
            path,
            modified,
        });
    }
    out.sort_by_key(order);
    Ok(out)
}

/// Sort key for a backup: the timestamp in its name, then when the file was
/// written, for several taken in the same second.
fn order(b: &Backup) -> (String, SystemTime) {
    let name = b
        .path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let stamp = name
        .strip_prefix("book-")
        .unwrap_or(&name)
        .chars()
        .take(15)
        .collect();
    (stamp, b.modified)
}

/// Back up into `dir` under a new timestamped name. `note` is added to the
/// name (for example "before-restore").
pub fn take(book: &Book, dir: &Path, note: Option<&str>) -> Result<PathBuf> {
    take_from(book.conn(), dir, note)
}

fn take_from(conn: &Connection, dir: &Path, note: Option<&str>) -> Result<PathBuf> {
    std::fs::create_dir_all(dir).map_err(|e| io(dir, e))?;
    let path = new_path(dir, note);
    write_copy(conn, &path)?;
    Ok(path)
}

/// A name in `dir` for a backup taken now, which no file has yet.
pub(crate) fn new_path(dir: &Path, note: Option<&str>) -> PathBuf {
    let stamp = Local::now().format("%Y%m%d-%H%M%S").to_string();
    let suffix = note.map(|n| format!("-{n}")).unwrap_or_default();
    let mut path = dir.join(format!("book-{stamp}{suffix}.sqlite"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("book-{stamp}-{n}{suffix}.sqlite"));
        n += 1;
    }
    path
}

/// Write a complete copy of the book to `dest`, which must not exist. Refused
/// once the book's file was replaced: a move removes that file after the copy.
pub fn write_to(book: &Book, dest: &Path) -> Result<()> {
    book.check_file()?;
    if dest.exists() {
        return Err(Error::invalid(format!(
            "{} already exists; choose a new file",
            dest.display()
        )));
    }
    if let Some(parent) = dest.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| io(parent, e))?;
    }
    write_copy(book.conn(), dest)
}

fn write_copy(conn: &Connection, dest: &Path) -> Result<()> {
    let dest = dest
        .to_str()
        .ok_or_else(|| Error::invalid(format!("{} is not a UTF-8 path", dest.display())))?;
    conn.execute("VACUUM INTO ?1", [dest])?;
    Ok(())
}

/// Delete the oldest backups so at most `keep` remain. Returns the deleted
/// paths.
pub fn prune(dir: &Path, keep: usize) -> Result<Vec<PathBuf>> {
    let all = list(dir)?;
    let extra = all.len().saturating_sub(keep);
    let mut gone = Vec::new();
    for b in all.into_iter().take(extra) {
        std::fs::remove_file(&b.path).map_err(|e| io(&b.path, e))?;
        gone.push(b.path);
    }
    Ok(gone)
}

/// Open the book at `path` the way the app does, first backing it up into
/// `dir` when opening would upgrade its schema. Returns the book and the
/// backup taken, if any.
pub fn open_upgrading(path: &Path, dir: &Path) -> Result<(Book, Option<PathBuf>)> {
    let mut taken = None;
    leftover::settle(path)?;
    if path.exists() {
        // Not read-only: after a crash in the middle of a change, SQLite first
        // has to write back what was there before.
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::default() - OpenFlags::SQLITE_OPEN_CREATE,
        )?;
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version > 0 && version < schema::LATEST {
            taken = Some(take_from(
                &conn,
                dir,
                Some(&format!("before-v{}", schema::LATEST)),
            )?);
        }
    }
    Ok((Book::open(path)?, taken))
}

/// Replace the book at `book_path` with the backup at `from`.
///
/// The backup is checked first: it must be a Nestegg book that passes
/// SQLite's integrity check and opens (upgrading its schema if it is older).
/// The current book is backed up into `dir` before it is replaced, and that
/// backup's path is returned. Nothing else may have the book open.
pub fn restore(book_path: &Path, from: &Path, dir: &Path) -> Result<Option<PathBuf>> {
    if !from.is_file() {
        return Err(Error::invalid(format!("{} is not a file", from.display())));
    }
    let staged = sibling(book_path, "restoring");
    remove_db(&staged)?;
    std::fs::copy(from, &staged).map_err(|e| io(from, e))?;
    if let Err(e) = check_restorable(&staged) {
        remove_db(&staged)?;
        return Err(e);
    }

    let safety = if book_path.exists() {
        let current = Book::open(book_path)?;
        let p = take(&current, dir, Some("before-restore"))?;
        drop(current);
        Some(p)
    } else {
        None
    };
    for ext in ["-wal", "-shm", "-journal"] {
        remove_file_if_present(&with_suffix(book_path, ext))?;
    }
    std::fs::rename(&staged, book_path).map_err(|e| io(book_path, e))?;
    Ok(safety)
}

fn check_restorable(path: &Path) -> Result<()> {
    {
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| not_a_book(path))?;
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(|_| not_a_book(path))?;
        let has_changes: bool = conn
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'changes')",
                [],
                |r| r.get(0),
            )
            .map_err(|_| not_a_book(path))?;
        if version < 1 || !has_changes {
            return Err(not_a_book(path));
        }
        if version > schema::LATEST {
            return Err(Error::invalid(format!(
                "{} is from a newer Nestegg (schema v{version}); update Nestegg first",
                path.display()
            )));
        }
        let check: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
        if check != "ok" {
            return Err(Error::invalid(format!(
                "{} is damaged: {check}",
                path.display()
            )));
        }
    }
    // Upgrade it now, so the restored book opens straight away.
    drop(Book::open(path)?);
    Ok(())
}

fn not_a_book(path: &Path) -> Error {
    Error::invalid(format!("{} is not a Nestegg book", path.display()))
}

fn sibling(book_path: &Path, tag: &str) -> PathBuf {
    with_suffix(book_path, &format!(".{tag}"))
}

pub(crate) fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

pub(crate) fn remove_db(path: &Path) -> Result<()> {
    remove_file_if_present(path)?;
    for ext in ["-wal", "-shm", "-journal"] {
        remove_file_if_present(&with_suffix(path, ext))?;
    }
    Ok(())
}

pub(crate) fn remove_file_if_present(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(io(path, e)),
    }
}

pub(crate) fn io(path: &Path, e: std::io::Error) -> Error {
    Error::Io(format!("{}: {e}", path.display()))
}
