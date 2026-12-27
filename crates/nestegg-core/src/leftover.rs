//! Changes that an older Nestegg left beside a book.
//!
//! Nestegg used to keep new changes in SQLite's write-ahead log,
//! `book.sqlite-wal`, until it folded them into the book. SQLite lays that file
//! over whatever `book.sqlite` it finds beside it, so when a sync tool had put
//! another copy there, what only that copy held was lost. A book is now kept
//! with a rollback journal, which leaves no such file, but one from an older
//! Nestegg can still be there, and is looked at before SQLite sees it.

use std::collections::HashSet;
use std::fs;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use rusqlite::config::DbConfig;
use rusqlite::{Connection, ErrorCode};

use crate::backup::{dir_for, io, new_path, remove_db, remove_file_if_present, with_suffix};
use crate::{Error, Result};

/// Fold changes left beside the book into it, when they belong to it. When
/// they don't, fail before anything is changed. Does nothing without any.
pub(crate) fn settle(path: &Path) -> Result<()> {
    // SQLite keeps the file beside the book that a link leads to.
    let book = if path.is_symlink() {
        fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
    } else {
        path.to_path_buf()
    };
    let changes = with_suffix(&book, "-wal");
    let dir = dir_for(path);
    sweep(&dir);
    if session(&changes)?.is_none() {
        return Ok(());
    }
    fs::create_dir_all(&dir).map_err(|e| io(&dir, e))?;
    let staged = Staged::new(&dir)?;
    if !staged.copy(&book, &changes)? {
        return Ok(());
    }
    let verdict = staged.judge()?;
    if let Verdict::Foreign = verdict {
        return Err(Error::Replaced {
            book: book.display().to_string(),
            changes: changes.display().to_string(),
        });
    }
    let in_use = !leave_wal(&Connection::open(&book)?)?;
    let cleared = session(&changes)?.is_none();
    match verdict {
        // Keep the file as it was, unless another program has the book open:
        // then the changes were in use rather than left behind.
        Verdict::Belong { keep: true } if cleared && !in_use => {
            let kept = new_path(&dir, Some("before-recovery"));
            fs::rename(&staged.book, &kept).map_err(|e| io(&kept, e))?;
        }
        // SQLite would put new changes in the log of a book that says it has
        // none, and after a crash they would look like another book's.
        Verdict::Folded if !cleared => {
            return Err(Error::Io(format!(
                "{} is from an older Nestegg and can't be cleared, though all of it is in the \
                 book; close every program that uses it, such as a sync client, and start again",
                changes.display()
            )));
        }
        _ => {}
    }
    Ok(())
}

/// Keep changes in the book itself from now on, or go on with the log when it
/// or its folder can't be written. False when another program has the book open
/// in the old way, which then goes on until both close it.
pub(crate) fn leave_wal(conn: &Connection) -> Result<bool> {
    // SQLite deletes the log next, but doesn't say when that fails. Emptied
    // first, a log that stays is one SQLite takes for none, whatever the book
    // becomes. So don't leave before it is empty.
    let emptied = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
        Ok(r.get::<_, i64>(0)? == 0)
    });
    match emptied {
        Ok(true) => {}
        Ok(false) => return Ok(false),
        Err(e) if busy(&e) => return Ok(false),
        Err(e) if unwritable(&e) => return Ok(true),
        Err(e) => return Err(e.into()),
    }
    match conn.pragma_update(None, "journal_mode", "DELETE") {
        Ok(()) => Ok(true),
        Err(e) if busy(&e) => Ok(false),
        Err(e) if unwritable(&e) => Ok(true),
        Err(e) => Err(e.into()),
    }
}

fn busy(e: &rusqlite::Error) -> bool {
    e.sqlite_error_code() == Some(ErrorCode::DatabaseBusy)
}

fn unwritable(e: &rusqlite::Error) -> bool {
    matches!(
        e.sqlite_error_code(),
        Some(ErrorCode::ReadOnly | ErrorCode::CannotOpen | ErrorCode::SystemIoFailure)
    )
}

/// The header of a write-ahead log. It has two random numbers that change each
/// time SQLite starts the file over. `None` when there is no file, or nothing
/// after the header.
fn session(changes: &Path) -> Result<Option<[u8; 32]>> {
    let mut start = Vec::new();
    match fs::File::open(changes) {
        Ok(f) => f
            .take(33)
            .read_to_end(&mut start)
            .map_err(|e| io(changes, e))?,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(io(changes, e)),
    };
    Ok(start.first_chunk().filter(|_| start.len() > 32).copied())
}

enum Verdict {
    /// The changes were made to this book. `keep` when the file without them
    /// is a whole book, worth a backup before they are folded in.
    Belong {
        keep: bool,
    },
    /// The book holds all of them already.
    Folded,
    Foreign,
}

/// Copies of the book and the changes to look into, removed when done.
struct Staged {
    book: PathBuf,
    changes: PathBuf,
    /// Locked while the copies are in use, so that those of a check that was
    /// killed can be told apart: the lock ends with its process.
    _lock: fs::File,
}

impl Staged {
    fn new(dir: &Path) -> Result<Self> {
        // A name is never used twice in one process. A sweep opens a lock by its
        // name first and locks it then, and by that time the name must not mean
        // the copies of a later check.
        static NEXT: AtomicU32 = AtomicU32::new(0);
        loop {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let stem = dir.join(format!("checking-{}-{n}", std::process::id()));
            let lock = with_suffix(&stem, ".lock");
            let file = match fs::File::create_new(&lock) {
                Ok(f) => f,
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(io(&lock, e)),
            };
            // A disk without locks has no sweep either.
            let _ = file.lock();
            // Swept before it was locked.
            if !lock.exists() {
                continue;
            }
            let book = with_suffix(&stem, ".sqlite");
            let changes = with_suffix(&book, ".changes");
            return Ok(Staged {
                book,
                changes,
                _lock: file,
            });
        }
    }

    /// Copy both as they are at one moment, although another program may be
    /// writing: while the changes are not started over, all that is written to
    /// the book is also in them. False when they are gone by now.
    fn copy(&self, book: &Path, changes: &Path) -> Result<bool> {
        for _ in 0..20 {
            let Some(before) = session(changes)? else {
                return Ok(false);
            };
            match fs::copy(book, &self.book) {
                Ok(_) => {}
                // Changes without a book: SQLite would delete them.
                Err(e) if e.kind() == ErrorKind::NotFound => {
                    fs::write(&self.book, []).map_err(|e| io(&self.book, e))?;
                }
                Err(e) => return Err(io(book, e)),
            }
            match fs::copy(changes, &self.changes) {
                Ok(_) => {}
                Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
                Err(e) => return Err(io(changes, e)),
            }
            if session(changes)? == Some(before) {
                return Ok(true);
            }
        }
        Err(Error::Io(format!(
            "{} keeps changing; try again in a moment",
            book.display()
        )))
    }

    fn judge(&self) -> Result<Verdict> {
        // Byte 18 of an SQLite file is 2 while it is used with a write-ahead
        // log. SQLite sets it before it makes the log, and deletes the log
        // before it resets it. Backups and books of this version have 1.
        let mut header = Vec::new();
        fs::File::open(&self.book)
            .and_then(|f| f.take(19).read_to_end(&mut header))
            .map_err(|e| io(&self.book, e))?;
        match header.get(18) {
            Some(2) => {}
            // Unless it couldn't delete the log, which then is all in the book.
            Some(1) if self.changes_nothing()? => return Ok(Verdict::Folded),
            _ => return Ok(Verdict::Foreign),
        }
        let alone = read(&self.book)?;
        let wal = with_suffix(&self.book, "-wal");
        remove_file_if_present(&wal)?;
        fs::rename(&self.changes, &wal).map_err(|e| io(&wal, e))?;
        let together = read(&self.book)?;
        Ok(match (alone, together) {
            (Some(alone), Some(together)) if alone.iter().all(|c| together.contains(c)) => {
                Verdict::Belong { keep: true }
            }
            (Some(_), _) => Verdict::Foreign,
            // Half folded in when the computer stopped: not whole without them.
            (None, Some(_)) => Verdict::Belong { keep: false },
            // Damaged either way, so this can't tell.
            (None, None) => Verdict::Belong { keep: true },
        })
    }
}

impl Staged {
    /// Whether the book is the same, to the byte, with the changes laid over it.
    fn changes_nothing(&self) -> Result<bool> {
        let before = fs::read(&self.book).map_err(|e| io(&self.book, e))?;
        let wal = with_suffix(&self.book, "-wal");
        fs::rename(&self.changes, &wal).map_err(|e| io(&wal, e))?;
        let fold = || -> rusqlite::Result<bool> {
            let conn = Connection::open(&self.book)?;
            conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
                Ok(r.get::<_, i64>(0)? == 0)
            })
        };
        match fold() {
            Ok(done) => {
                let after = fs::read(&self.book).map_err(|e| io(&self.book, e))?;
                Ok(done && session(&wal)?.is_none() && after == before)
            }
            Err(e) if damaged(&e) => Ok(false),
            Err(e) => Err(e.into()),
        }
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        remove_copies(&self.book);
    }
}

/// Remove the copies of a check, and last its lock: while a copy is left, so is
/// the lock, for a later sweep.
fn remove_copies(book: &Path) {
    let changes = with_suffix(book, ".changes");
    if remove_db(book).is_ok() && remove_file_if_present(&changes).is_ok() {
        let _ = remove_file_if_present(&book.with_extension("lock"));
    }
}

/// Remove the copies of checks whose process is gone. Failing is no reason not
/// to open the book.
fn sweep(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let of_a_check = name
            .to_str()
            .and_then(|n| n.strip_prefix("checking-")?.strip_suffix(".lock"))
            .and_then(|n| n.split_once('-'))
            .is_some_and(|(pid, n)| pid.parse::<u32>().is_ok() && n.parse::<u32>().is_ok());
        if !of_a_check {
            continue;
        }
        if let Ok(lock) = fs::File::open(entry.path())
            && lock.try_lock().is_ok()
        {
            remove_copies(&entry.path().with_extension("sqlite"));
        }
    }
}

/// The change log of a book: each change's id and time. `None` when the file
/// is damaged.
fn read(path: &Path) -> Result<Option<HashSet<(i64, String)>>> {
    let log = || -> rusqlite::Result<_> {
        let conn = Connection::open(path)?;
        conn.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
        let check: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
        if check != "ok" {
            return Ok(None);
        }
        // A new book has no tables yet when all of it is in the changes.
        if !conn.table_exists(None, "changes")? {
            return Ok(Some(HashSet::new()));
        }
        conn.prepare("SELECT id, at FROM changes")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()
            .map(Some)
    };
    match log() {
        Err(e) if damaged(&e) => Ok(None),
        other => Ok(other?),
    }
}

fn damaged(e: &rusqlite::Error) -> bool {
    matches!(
        e.sqlite_error_code(),
        Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sweep_that_is_late_leaves_the_next_check_alone() {
        let dir = std::env::temp_dir().join(format!("nestegg-late-sweep-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let first = Staged::new(&dir).unwrap();
        // A sweep that has found the first check's lock, but not locked it yet.
        let lock = first.book.with_extension("lock");
        let found = fs::File::open(&lock).unwrap();
        drop(first);
        let second = Staged::new(&dir).unwrap();
        fs::write(&second.book, "copy").unwrap();
        found.try_lock().unwrap();
        remove_copies(&lock.with_extension("sqlite"));
        assert_eq!(fs::read(&second.book).unwrap(), b"copy");
        assert!(second.book.with_extension("lock").exists());
        drop(second);
        let _ = fs::remove_dir_all(&dir);
    }
}
