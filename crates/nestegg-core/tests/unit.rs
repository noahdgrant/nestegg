//! Several changes saved as one unit: what a failure, a kill, another Nestegg
//! or a sync tool does to it in the middle. A program of its own, for the full
//! disk is made in all of SQLite.

use std::ffi::{CStr, c_int, c_void};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Once, OnceLock};
use std::time::Duration;

use nestegg_core::{Action, Book, Ctx, UndoTarget};
use rusqlite::ffi;
use serde_json::json;

type Open = unsafe extern "C" fn(
    *mut ffi::sqlite3_vfs,
    ffi::sqlite3_filename,
    *mut ffi::sqlite3_file,
    c_int,
    *mut c_int,
) -> c_int;
static OPEN: OnceLock<Open> = OnceLock::new();

/// Let every write to a journal opened in a folder that has a file named `full`
/// fail as on a full disk.
unsafe extern "C" fn open(
    vfs: *mut ffi::sqlite3_vfs,
    name: ffi::sqlite3_filename,
    file: *mut ffi::sqlite3_file,
    flags: c_int,
    out: *mut c_int,
) -> c_int {
    unsafe extern "C" fn write(
        _: *mut ffi::sqlite3_file,
        _: *const c_void,
        _: c_int,
        _: ffi::sqlite3_int64,
    ) -> c_int {
        ffi::SQLITE_FULL
    }
    let rc = unsafe { OPEN.get().unwrap()(vfs, name, file, flags, out) };
    if rc == ffi::SQLITE_OK && flags & ffi::SQLITE_OPEN_MAIN_JOURNAL != 0 {
        let path = Path::new(unsafe { CStr::from_ptr(name) }.to_str().unwrap());
        if path.with_file_name("full").exists() {
            unsafe {
                let mut methods = std::ptr::read((*file).pMethods);
                methods.xWrite = Some(write);
                (*file).pMethods = Box::leak(Box::new(methods));
            }
        }
    }
    rc
}

/// A new book in a folder of its own, with one account.
fn scratch(name: &str) -> (PathBuf, Book) {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        ffi::sqlite3_initialize();
        let mut vfs = std::ptr::read(ffi::sqlite3_vfs_find(std::ptr::null()));
        OPEN.set(vfs.xOpen.unwrap()).unwrap();
        vfs.xOpen = Some(open);
        vfs.zName = c"full".as_ptr();
        vfs.pNext = std::ptr::null_mut();
        assert_eq!(
            ffi::sqlite3_vfs_register(Box::leak(Box::new(vfs)), 1),
            ffi::SQLITE_OK
        );
    });
    let dir = std::env::temp_dir().join(format!("nestegg-unit-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("book.sqlite");
    let mut book = Book::open(&path).unwrap();
    add(&mut book, "Kept").unwrap();
    (path, book)
}

fn add(book: &mut Book, name: &str) -> nestegg_core::Result<()> {
    let action: Action =
        serde_json::from_value(json!({"action": "account.create", "name": name, "kind": "asset"}))
            .unwrap();
    book.apply(&Ctx::user(), action).map(|_| ())
}

fn names(book: &Book) -> Vec<String> {
    book.query("SELECT name FROM v_accounts WHERE name != 'Uncategorized' ORDER BY id")
        .unwrap()
        .rows
        .iter()
        .map(|r| r["name"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn others_read_the_book_as_it_was_until_a_unit_ends() {
    let (path, mut book) = scratch("read");
    let other = Book::open(&path).unwrap();
    book.begin_unit().unwrap();
    // More than SQLite keeps in memory unless told to.
    let big = "x".repeat(3_000_000);
    add(&mut book, &big).unwrap();
    add(&mut book, "One").unwrap();
    assert_eq!(names(&other), ["Kept"]);
    // The command line opens the book and may not be held up.
    assert_eq!(names(&Book::open(&path).unwrap()), ["Kept"]);
    book.end_unit(true).unwrap();
    assert_eq!(names(&other), ["Kept", &big, "One"]);
}

#[test]
fn a_kill_in_the_middle_of_a_unit_leaves_nothing_of_it() {
    let (path, mut book) = scratch("kill");
    book.begin_unit().unwrap();
    add(&mut book, "One").unwrap();
    add(&mut book, "Two").unwrap();
    // The files as a kill at this point leaves them.
    let killed = path.with_file_name("killed.sqlite");
    fs::copy(&path, &killed).unwrap();
    fs::copy(
        path.with_file_name("book.sqlite-journal"),
        path.with_file_name("killed.sqlite-journal"),
    )
    .unwrap();
    assert_eq!(names(&Book::open(&killed).unwrap()), ["Kept"]);
}

#[test]
fn a_unit_inside_another_is_saved_with_it() {
    let (path, mut book) = scratch("nested");
    book.begin_unit().unwrap();
    add(&mut book, "One").unwrap();
    book.begin_unit().unwrap();
    add(&mut book, "Dropped").unwrap();
    book.end_unit(false).unwrap();
    book.begin_unit().unwrap();
    add(&mut book, "Two").unwrap();
    book.end_unit(true).unwrap();
    assert_eq!(names(&Book::open(&path).unwrap()), ["Kept"]);
    // A change that is refused doesn't cost the rest.
    let refused = book.undo(&Ctx::user(), UndoTarget::Change(999));
    assert!(refused.is_err());
    book.end_unit(true).unwrap();
    assert_eq!(names(&Book::open(&path).unwrap()), ["Kept", "One", "Two"]);
    assert!(book.end_unit(true).is_err(), "no unit is open");
}

#[test]
fn another_change_waits_for_a_unit_to_end_and_both_are_kept() {
    let (path, mut book) = scratch("wait");
    book.begin_unit().unwrap();
    add(&mut book, "One").unwrap();
    let (tx, rx) = channel();
    let other = {
        let path = path.clone();
        std::thread::spawn(move || {
            let mut book = Book::open(&path).unwrap();
            tx.send(add(&mut book, "Theirs")).unwrap();
        })
    };
    // It neither fails nor goes through.
    let early = rx.recv_timeout(Duration::from_millis(300));
    assert!(matches!(early, Err(RecvTimeoutError::Timeout)), "{early:?}");
    add(&mut book, "Two").unwrap();
    book.end_unit(true).unwrap();
    rx.recv().unwrap().unwrap();
    other.join().unwrap();
    assert_eq!(names(&book), ["Kept", "One", "Two", "Theirs"]);
}

#[test]
fn a_full_disk_in_the_middle_of_a_unit_saves_nothing_of_it() {
    let (path, mut book) = scratch("full");
    let before = fs::read(&path).unwrap();
    let full = path.with_file_name("full");
    fs::write(&full, "").unwrap();
    book.begin_unit().unwrap();
    // As plugins do that ignore an error and go on, also once there is room.
    assert!(add(&mut book, "One").is_err());
    fs::remove_file(&full).unwrap();
    let _ = add(&mut book, "Two");
    let err = book.end_unit(true).unwrap_err().to_string();
    assert!(err.contains("nothing of this was saved"), "{err}");
    assert!(err.contains("full"), "{err}");
    assert!(fs::read(&path).unwrap() == before, "the book changed");

    add(&mut book, "Later").unwrap();
    drop(book);
    assert_eq!(names(&Book::open(&path).unwrap()), ["Kept", "Later"]);
}

/// A copy of the book, as another computer changed it, that SQLite can't tell
/// from this one by its count of changes.
#[cfg(unix)]
fn theirs(path: &Path) -> PathBuf {
    let other = path.with_file_name("other.sqlite");
    fs::copy(path, &other).unwrap();
    let mut book = Book::open(&other).unwrap();
    add(&mut book, "Theirs").unwrap();
    other
}

#[cfg(unix)]
#[test]
fn a_copy_that_replaces_the_book_in_the_middle_of_a_unit_is_left_alone() {
    for by_rename in [true, false] {
        let (path, mut book) = scratch("replaced");
        let other = theirs(&path);
        let copy = fs::read(&other).unwrap();
        book.begin_unit().unwrap();
        add(&mut book, "One").unwrap();
        if by_rename {
            fs::rename(&other, &path).unwrap();
        } else {
            fs::write(&path, &copy).unwrap();
        }
        let err = book.end_unit(true).unwrap_err().to_string();
        let said = if by_rename {
            "this change was not saved"
        } else {
            "nothing of it was saved"
        };
        assert!(err.contains(said), "{err}");
        assert!(fs::read(&path).unwrap() == copy, "the copy changed");
        // Written into the same file, the book goes on with the new copy.
        assert_eq!(add(&mut book, "Later").is_ok(), !by_rename);
        drop(book);
        let expected: &[&str] = if by_rename {
            &["Kept", "Theirs"]
        } else {
            &["Kept", "Theirs", "Later"]
        };
        assert_eq!(names(&Book::open(&path).unwrap()), expected);
    }
}

#[cfg(unix)]
#[test]
fn an_older_nestegg_that_folds_its_log_in_during_a_unit_does_not_stop_it() {
    let (path, book) = scratch("log");
    drop(book);
    let old = rusqlite::Connection::open(&path).unwrap();
    old.execute_batch(
        "PRAGMA journal_mode = WAL;
         INSERT INTO accounts (name, kind) VALUES ('Theirs', 'asset');",
    )
    .unwrap();
    let mut book = Book::open(&path).unwrap();
    add(&mut book, "One").unwrap();
    old.execute_batch("INSERT INTO accounts (name, kind) VALUES ('Theirs 2', 'asset');")
        .unwrap();
    let before = fs::read(&path).unwrap();
    book.begin_unit().unwrap();
    add(&mut book, "Two").unwrap();
    old.query_row("PRAGMA wal_checkpoint", [], |_| Ok(()))
        .unwrap();
    assert!(fs::read(&path).unwrap() != before);
    book.end_unit(true).unwrap();
    assert_eq!(names(&book), ["Kept", "Theirs", "One", "Theirs 2", "Two"]);
}
