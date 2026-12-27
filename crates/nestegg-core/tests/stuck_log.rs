//! An older Nestegg's `book.sqlite-wal` that can't be deleted, as when a sync
//! client or a virus scanner has it open on Windows. SQLite ignores that. The
//! tests are a program of their own, for the failure is made in all of SQLite.

use std::ffi::{CStr, c_char, c_int};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Once;

use nestegg_core::{Action, Book, Ctx, backup};
use rusqlite::{Connection, ffi};
use serde_json::json;

type Delete = unsafe extern "C" fn(*mut ffi::sqlite3_vfs, *const c_char, c_int) -> c_int;
static DELETE: std::sync::OnceLock<Delete> = std::sync::OnceLock::new();

/// Fail to delete a log in a folder that has a file named `stuck`.
unsafe extern "C" fn delete(vfs: *mut ffi::sqlite3_vfs, name: *const c_char, sync: c_int) -> c_int {
    let path = Path::new(unsafe { CStr::from_ptr(name) }.to_str().unwrap());
    if path.to_str().unwrap().ends_with("book.sqlite-wal") && path.with_file_name("stuck").exists()
    {
        return ffi::SQLITE_IOERR_DELETE;
    }
    unsafe { DELETE.get().unwrap()(vfs, name, sync) }
}

type Open = unsafe extern "C" fn(
    *mut ffi::sqlite3_vfs,
    ffi::sqlite3_filename,
    *mut ffi::sqlite3_file,
    c_int,
    *mut c_int,
) -> c_int;
static OPEN: std::sync::OnceLock<Open> = std::sync::OnceLock::new();

/// Fail to empty a log too in a folder that has a file named `stuck-full`.
unsafe extern "C" fn open(
    vfs: *mut ffi::sqlite3_vfs,
    name: ffi::sqlite3_filename,
    file: *mut ffi::sqlite3_file,
    flags: c_int,
    out: *mut c_int,
) -> c_int {
    unsafe extern "C" fn truncate(_: *mut ffi::sqlite3_file, _: ffi::sqlite3_int64) -> c_int {
        ffi::SQLITE_IOERR_TRUNCATE
    }
    let rc = unsafe { OPEN.get().unwrap()(vfs, name, file, flags, out) };
    if rc == ffi::SQLITE_OK && flags & ffi::SQLITE_OPEN_WAL != 0 {
        let path = Path::new(unsafe { CStr::from_ptr(name) }.to_str().unwrap());
        if path.with_file_name("stuck-full").exists() {
            unsafe {
                let mut methods = std::ptr::read((*file).pMethods);
                methods.xTruncate = Some(truncate);
                (*file).pMethods = Box::leak(Box::new(methods));
            }
        }
    }
    rc
}

fn scratch(name: &str) -> PathBuf {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        ffi::sqlite3_initialize();
        let mut vfs = std::ptr::read(ffi::sqlite3_vfs_find(std::ptr::null()));
        DELETE.set(vfs.xDelete.unwrap()).unwrap();
        vfs.xDelete = Some(delete);
        OPEN.set(vfs.xOpen.unwrap()).unwrap();
        vfs.xOpen = Some(open);
        vfs.zName = c"stuck".as_ptr();
        vfs.pNext = std::ptr::null_mut();
        assert_eq!(
            ffi::sqlite3_vfs_register(Box::leak(Box::new(vfs)), 1),
            ffi::SQLITE_OK
        );
    });
    let dir = std::env::temp_dir().join(format!("nestegg-stuck-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn add(book: &mut Book, name: &str) {
    let action: Action =
        serde_json::from_value(json!({"action": "account.create", "name": name, "kind": "asset"}))
            .unwrap();
    book.apply(&Ctx::user(), action).unwrap();
}

fn names(path: &Path) -> Vec<String> {
    let backups = backup::dir_for(path);
    let (book, _) = backup::open_upgrading(path, &backups).unwrap();
    book.query("SELECT name FROM v_accounts WHERE name != 'Uncategorized' ORDER BY id")
        .unwrap()
        .rows
        .iter()
        .map(|r| r["name"].as_str().unwrap().to_string())
        .collect()
}

/// A book that an older Nestegg was killed on, with one account in the file and
/// one in the log, which can't be deleted. Returns the book and the log.
fn killed(name: &str) -> (PathBuf, PathBuf) {
    let dir = scratch(name);
    let (path, log) = (dir.join("book.sqlite"), dir.join("book.sqlite-wal"));
    add(&mut Book::open(&path).unwrap(), "Shared");
    let conn = Connection::open(&path).unwrap();
    conn.pragma_update(None, "journal_mode", "WAL").unwrap();
    conn.execute_batch(
        "BEGIN;
         INSERT INTO accounts (name, kind) VALUES ('Mine', 'asset');
         INSERT INTO changes (at, actor, action, args_json, inverse_json)
         VALUES ('at-mine', 'user', 'account.create', '{}', '[]');
         COMMIT;",
    )
    .unwrap();
    let (book, changes) = (fs::read(&path).unwrap(), fs::read(&log).unwrap());
    drop(conn);
    fs::write(&path, book).unwrap();
    fs::write(&log, changes).unwrap();
    fs::write(dir.join("stuck"), "").unwrap();
    (path, log)
}

#[test]
fn a_log_that_stays_is_harmless_as_the_book_moves_on() {
    // One that can be emptied but not deleted, and one that can't be either.
    for full in [false, true] {
        let (path, log) = killed(if full { "moves-on-full" } else { "moves-on" });
        let stuck = ["stuck", "stuck-full"].map(|f| path.with_file_name(f));
        if full {
            fs::write(&stuck[1], "").unwrap();
        }
        assert_eq!(names(&path), ["Shared", "Mine"]);

        let mut expected = vec!["Shared".to_string(), "Mine".to_string()];
        for name in ["One", "Two", "Three"] {
            let mut book = Book::open(&path).unwrap();
            add(&mut book, name);
            expected.push(name.to_string());
            // A kill at this point leaves the files as they are now.
            let killed = path.with_file_name(name).join("book.sqlite");
            fs::create_dir(killed.parent().unwrap()).unwrap();
            fs::copy(&path, &killed).unwrap();
            fs::copy(&log, killed.with_file_name("book.sqlite-wal")).unwrap();
            assert_eq!(names(&killed), expected);
            drop(book);
            assert_eq!(names(&path), expected);
            assert_eq!(fs::metadata(&log).unwrap().len() > 0, full);
        }

        for file in stuck {
            let _ = fs::remove_file(file);
        }
        assert_eq!(names(&path), expected);
        add(&mut Book::open(&path).unwrap(), "Later");
        expected.push("Later".to_string());
        assert_eq!(names(&path), expected);
        if full {
            assert!(!log.exists());
        }
    }
}

/// What SQLite leaves when it can't delete the log: all of it is in the book,
/// which no longer says that it has one.
fn folded(name: &str) -> (PathBuf, PathBuf) {
    let (path, log) = killed(name);
    let conn = Connection::open(&path).unwrap();
    conn.pragma_update(None, "journal_mode", "DELETE").unwrap();
    drop(conn);
    assert_eq!(fs::read(&path).unwrap()[18], 1);
    assert!(fs::metadata(&log).unwrap().len() > 32);
    (path, log)
}

#[test]
fn a_log_that_is_in_the_book_already_does_not_stop_it() {
    for stuck in [true, false] {
        let (path, log) = folded("folded");
        if !stuck {
            fs::remove_file(path.with_file_name("stuck")).unwrap();
        }
        assert_eq!(names(&path), ["Shared", "Mine"]);
        add(&mut Book::open(&path).unwrap(), "Later");
        assert_eq!(names(&path), ["Shared", "Mine", "Later"]);
        assert_eq!(log.exists(), stuck);
    }
}

#[test]
fn a_log_that_is_in_the_book_already_and_cannot_be_emptied_stops_it_only_until_it_can() {
    let (path, log) = folded("folded-full");
    let full = path.with_file_name("stuck-full");
    fs::write(&full, "").unwrap();
    let before = fs::read(&path).unwrap();
    for _ in 0..2 {
        let err = Book::open(&path).err().unwrap().to_string();
        assert!(err.contains("can't be cleared"), "{err}");
        assert!(err.contains(log.to_str().unwrap()), "{err}");
        assert_eq!(fs::read(&path).unwrap(), before);
    }
    fs::remove_file(&full).unwrap();
    assert_eq!(names(&path), ["Shared", "Mine"]);
}

#[test]
fn an_old_log_that_comes_back_after_the_book_moved_on_is_refused() {
    let (path, log) = folded("comes-back");
    let old = fs::read(&log).unwrap();
    add(&mut Book::open(&path).unwrap(), "Later");
    // A sync tool can put a deleted file back.
    fs::write(&log, &old).unwrap();
    let before = fs::read(&path).unwrap();
    let err = Book::open(&path).err().unwrap().to_string();
    assert!(err.contains("nothing was changed"), "{err}");
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(fs::read(&log).unwrap(), old);

    fs::rename(&log, path.with_file_name("aside")).unwrap();
    assert_eq!(names(&path), ["Shared", "Mine", "Later"]);
}

#[test]
fn a_restore_works_once_the_log_can_be_deleted() {
    let (path, _) = folded("restore");
    fs::remove_file(path.with_file_name("stuck")).unwrap();
    let backups = backup::dir_for(&path);
    let saved = backup::take(&Book::open(&path).unwrap(), &backups, None).unwrap();
    add(&mut Book::open(&path).unwrap(), "Mistake");
    backup::restore(&path, &saved, &backups).unwrap();
    assert_eq!(names(&path), ["Shared", "Mine"]);
}
