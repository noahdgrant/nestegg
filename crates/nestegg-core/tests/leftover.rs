//! Changes an older Nestegg left in `book.sqlite-wal`, and books that another
//! program, such as a sync tool, puts in the place of one in use.

use std::fs;
use std::path::{Path, PathBuf};

use nestegg_core::{Action, Book, Ctx, backup};
use rusqlite::Connection;
use serde_json::json;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nestegg-leftover-{}-{name}", std::process::id()));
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

fn names(book: &Book) -> Vec<String> {
    book.query("SELECT name FROM v_accounts WHERE name != 'Uncategorized' ORDER BY id")
        .unwrap()
        .rows
        .iter()
        .map(|r| r["name"].as_str().unwrap().to_string())
        .collect()
}

fn wal(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push("-wal");
    PathBuf::from(s)
}

/// A book with one account, as an older Nestegg keeps it.
fn old_book(path: &Path) {
    add(&mut Book::open(path).unwrap(), "Shared");
    let conn = Connection::open(path).unwrap();
    conn.pragma_update(None, "journal_mode", "WAL").unwrap();
}

/// Add accounts the way an older Nestegg does, whose changes wait beside the
/// book while the connection is open.
fn old_edit(path: &Path, accounts: &[&str]) -> Connection {
    let conn = Connection::open(path).unwrap();
    conn.pragma_update(None, "journal_mode", "WAL").unwrap();
    for name in accounts {
        conn.execute_batch(&format!(
            "BEGIN;
             INSERT INTO accounts (name, kind) VALUES ('{name}', 'asset');
             INSERT INTO changes (at, actor, action, args_json, inverse_json)
             VALUES ('at-{name}', 'user', 'account.create', '{{}}', '[]');
             COMMIT;"
        ))
        .unwrap();
    }
    conn
}

/// Leave the book as a crash of an older Nestegg does: its changes stay beside
/// it.
fn crash(path: &Path, conn: Connection) {
    let (book, changes) = (fs::read(path).unwrap(), fs::read(wal(path)).unwrap());
    assert!(changes.len() > 32);
    drop(conn);
    fs::write(path, book).unwrap();
    fs::write(wal(path), changes).unwrap();
}

/// Everything in the folder but what `backup` made, to see that nothing changed.
fn files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_file())
        .map(|p| (p.clone(), fs::read(p).unwrap()))
        .collect();
    out.sort();
    out
}

/// Opening is refused by every way in and changes nothing; doing what the
/// message says opens the book that is there now.
fn refused_then_opens(path: &Path, expected: &[&str]) {
    let dir = path.parent().unwrap();
    let backups = backup::dir_for(path);
    let before = files(dir);
    for err in [
        Book::open(path).err().unwrap(),
        backup::open_upgrading(path, &backups).err().unwrap(),
    ] {
        let err = err.to_string();
        assert!(err.contains("nothing was changed"), "{err}");
        assert!(err.contains(wal(path).to_str().unwrap()), "{err}");
    }
    assert!(files(dir) == before, "the folder changed");
    assert_eq!(fs::read_dir(&backups).unwrap().count(), 0);

    fs::rename(wal(path), dir.join("set-aside")).unwrap();
    assert_eq!(names(&Book::open(path).unwrap()), expected);
}

#[test]
fn an_open_book_leaves_no_changes_beside_it() {
    let path = scratch("none").join("book.sqlite");
    let mut book = Book::open(&path).unwrap();
    add(&mut book, "Mine");
    assert!(!wal(&path).exists());

    // So another copy put there meanwhile is read as it is, after the program
    // that had the book open ends.
    let other = path.with_file_name("other.sqlite");
    let mut copy = Book::open(&other).unwrap();
    add(&mut copy, "Theirs");
    drop(copy);
    if cfg!(unix) {
        fs::rename(&other, &path).unwrap();
        drop(book);
    } else {
        drop(book);
        fs::copy(&other, &path).unwrap();
    }
    assert_eq!(names(&Book::open(&path).unwrap()), ["Theirs"]);
}

#[test]
fn a_copy_written_over_the_open_book_keeps_what_it_holds() {
    let path = scratch("overwritten").join("book.sqlite");
    drop(Book::open(&path).unwrap());
    let other = path.with_file_name("other.sqlite");
    fs::copy(&path, &other).unwrap();
    // As many changes in both, so SQLite's own count of them is the same.
    let mut book = Book::open(&path).unwrap();
    add(&mut book, "Mine");
    add(&mut Book::open(&other).unwrap(), "Theirs");
    fs::write(&path, fs::read(&other).unwrap()).unwrap();

    add(&mut book, "Later");
    assert_eq!(names(&book), ["Theirs", "Later"]);
    drop(book);
    assert_eq!(names(&Book::open(&path).unwrap()), ["Theirs", "Later"]);
}

#[test]
fn old_changes_are_not_laid_over_a_copy_from_this_version() {
    let path = scratch("new-copy").join("book.sqlite");
    old_book(&path);
    let other = path.with_file_name("other.sqlite");
    fs::copy(&path, &other).unwrap();
    crash(&path, old_edit(&path, &["Mine"]));
    add(&mut Book::open(&other).unwrap(), "Theirs");
    fs::rename(&other, &path).unwrap();
    refused_then_opens(&path, &["Shared", "Theirs"]);
}

#[test]
fn old_changes_are_not_laid_over_a_copy_from_an_older_version() {
    for theirs in [&["Theirs"][..], &["Theirs", "Theirs 2", "Theirs 3"]] {
        let path = scratch("old-copy").join("book.sqlite");
        old_book(&path);
        let other = path.with_file_name("other.sqlite");
        fs::copy(&path, &other).unwrap();
        crash(&path, old_edit(&path, &["Mine", "Mine 2"]));
        drop(old_edit(&other, theirs));
        fs::rename(&other, &path).unwrap();
        refused_then_opens(&path, &[&["Shared"], theirs].concat());
    }
}

#[test]
fn old_changes_are_not_laid_over_a_backup_copied_by_hand() {
    let path = scratch("backup-by-hand").join("book.sqlite");
    old_book(&path);
    let conn = old_edit(&path, &["Kept"]);
    let saved = path.with_file_name("saved.sqlite");
    conn.execute("VACUUM INTO ?1", [saved.to_str().unwrap()])
        .unwrap();
    drop(conn);
    crash(&path, old_edit(&path, &["Mistake"]));
    fs::copy(&saved, &path).unwrap();
    refused_then_opens(&path, &["Shared", "Kept"]);
}

#[test]
fn old_changes_without_their_book_are_not_thrown_away() {
    let path = scratch("no-book").join("book.sqlite");
    old_book(&path);
    crash(&path, old_edit(&path, &["Mine"]));
    fs::remove_file(&path).unwrap();
    refused_then_opens(&path, &[]);
}

#[test]
fn a_crash_of_an_older_version_loses_nothing() {
    let path = scratch("crash").join("book.sqlite");
    old_book(&path);
    crash(&path, old_edit(&path, &["Mine", "Mine 2"]));
    let backups = backup::dir_for(&path);
    let (mut book, _) = backup::open_upgrading(&path, &backups).unwrap();
    assert_eq!(names(&book), ["Shared", "Mine", "Mine 2"]);
    add(&mut book, "Later");
    assert!(!wal(&path).exists());
    drop(book);

    // The file as it was before the changes went in is kept, and is a backup
    // like any other.
    let kept = backup::list(&backups).unwrap();
    assert_eq!(kept.len(), 1);
    let kept = &kept[0].path;
    assert!(kept.to_str().unwrap().contains("before-recovery"));
    assert_eq!(fs::read_dir(&backups).unwrap().count(), 1);
    backup::restore(&path, kept, &backups).unwrap();
    assert_eq!(names(&Book::open(&path).unwrap()), ["Shared"]);
}

#[test]
fn a_crash_while_the_changes_were_folded_in_loses_nothing() {
    // Each page of the book is either from before the changes or after them.
    let path = scratch("half-folded").join("book.sqlite");
    old_book(&path);
    let before = fs::read(&path).unwrap();
    let conn = old_edit(&path, &["Mine", "Mine 2"]);
    let changes = fs::read(wal(&path)).unwrap();
    drop(conn);
    let after = fs::read(&path).unwrap();
    const PAGE: usize = 4096;
    let changed: Vec<usize> = (0..after.len() / PAGE)
        .filter(|p| before.get(p * PAGE..(p + 1) * PAGE) != Some(&after[p * PAGE..(p + 1) * PAGE]))
        .collect();
    assert!(changed.len() > 1);
    for done in 0..=changed.len() {
        let mut half = before.clone();
        half.resize(after.len(), 0);
        for p in &changed[..done] {
            half[p * PAGE..(p + 1) * PAGE].copy_from_slice(&after[p * PAGE..(p + 1) * PAGE]);
        }
        fs::write(&path, half).unwrap();
        fs::write(wal(&path), &changes).unwrap();
        let book = Book::open(&path).unwrap();
        assert_eq!(names(&book), ["Shared", "Mine", "Mine 2"], "{done}");
    }
}

#[test]
fn a_crash_on_the_first_run_of_an_older_version_opens() {
    let path = scratch("first-run").join("book.sqlite");
    let conn = Connection::open(&path).unwrap();
    conn.pragma_update(None, "journal_mode", "WAL").unwrap();
    conn.execute_batch("CREATE TABLE started (id INTEGER); DROP TABLE started;")
        .unwrap();
    crash(&path, conn);
    assert!(names(&Book::open(&path).unwrap()).is_empty());
}

#[test]
fn a_crash_in_the_middle_of_a_change_leaves_the_book_as_it_was_before() {
    let path = scratch("mid-change").join("book.sqlite");
    add(&mut Book::open(&path).unwrap(), "Kept");
    let whole = fs::read(&path).unwrap();
    let journal = path.with_file_name("book.sqlite-journal");
    let conn = Connection::open(&path).unwrap();
    // With no room to remember pages, SQLite writes them before the commit.
    conn.execute_batch(
        "PRAGMA cache_size = 1; PRAGMA cache_spill = 1; BEGIN;
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 2000)
         INSERT INTO accounts (name, kind) SELECT 'Half ' || i, 'asset' FROM n;",
    )
    .unwrap();
    let (half, saved) = (fs::read(&path).unwrap(), fs::read(&journal).unwrap());
    assert!(half != whole);
    drop(conn);
    fs::write(&path, half).unwrap();
    fs::write(&journal, saved).unwrap();

    let (book, _) = backup::open_upgrading(&path, &backup::dir_for(&path)).unwrap();
    assert_eq!(names(&book), ["Kept"]);
    assert!(!journal.exists());
}

#[test]
fn a_book_copied_with_its_changes_opens() {
    let dir = scratch("copied");
    let path = dir.join("book.sqlite");
    old_book(&path);
    let _open = old_edit(&path, &["Mine"]);
    let copy = dir.join("copy.sqlite");
    fs::copy(&path, &copy).unwrap();
    fs::copy(wal(&path), wal(&copy)).unwrap();
    assert_eq!(names(&Book::open(&copy).unwrap()), ["Shared", "Mine"]);
}

#[test]
fn a_book_that_an_older_version_has_open_can_be_used_beside_it() {
    let path = scratch("beside").join("book.sqlite");
    old_book(&path);
    let old = old_edit(&path, &["Mine"]);
    let mut book = Book::open(&path).unwrap();
    add(&mut book, "Later");
    let n: i64 = old
        .query_row("SELECT COUNT(*) FROM accounts", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 4);
    // Not left behind, so no backup of it each time.
    assert_eq!(
        fs::read_dir(backup::dir_for(&path)).unwrap().count(),
        0,
        "files left in the backups folder"
    );
    drop((old, book));
    assert_eq!(
        names(&Book::open(&path).unwrap()),
        ["Shared", "Mine", "Later"]
    );
    assert!(!wal(&path).exists());
}

#[test]
fn two_open_books_see_each_others_changes() {
    let path = scratch("two").join("book.sqlite");
    let mut a = Book::open(&path).unwrap();
    let mut b = Book::open(&path).unwrap();
    add(&mut a, "One");
    add(&mut b, "Two");
    assert_eq!(names(&a), ["One", "Two"]);
}

#[cfg(unix)]
#[test]
fn a_book_in_a_folder_that_became_read_only_opens_with_every_change() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch("read-only");
    let path = dir.join("book.sqlite");
    old_book(&path);
    fs::create_dir(backup::dir_for(&path)).unwrap();
    // As a kill leaves it, with SQLite's third file there too.
    let conn = old_edit(&path, &["Mine"]);
    let shm = dir.join("book.sqlite-shm");
    let index = fs::read(&shm).unwrap();
    crash(&path, conn);
    fs::write(&shm, index).unwrap();

    let mode = |m| fs::set_permissions(&dir, fs::Permissions::from_mode(m)).unwrap();
    mode(0o555);
    let mut expected = vec!["Shared".to_string(), "Mine".to_string()];
    let opened: Vec<_> = ["One", "Two"]
        .iter()
        .map(|name| {
            let mut book = Book::open(&path).map_err(|e| e.to_string())?;
            add(&mut book, name);
            Ok::<_, String>(names(&book))
        })
        .collect();
    mode(0o755);
    for (names, name) in opened.into_iter().zip(["One", "Two"]) {
        expected.push(name.to_string());
        assert_eq!(names.unwrap(), expected);
    }
    // The folder can be written again.
    assert_eq!(names(&Book::open(&path).unwrap()), expected);
    assert!(!wal(&path).exists());
}

#[test]
fn copies_of_a_check_that_was_killed_are_removed_and_nothing_else() {
    let path = scratch("sweep").join("book.sqlite");
    let mut book = Book::open(&path).unwrap();
    add(&mut book, "Mine");
    let backups = backup::dir_for(&path);
    backup::take(&book, &backups, None).unwrap();
    drop(book);
    let put = |name: &str| fs::write(backups.join(name), "x").unwrap();
    let left = |pid: &str| {
        [
            "lock",
            "sqlite",
            "sqlite-wal",
            "sqlite-shm",
            "sqlite.changes",
        ]
        .map(|end| format!("checking-{pid}-0.{end}"))
    };
    for name in left("1").iter().chain(&left("2")) {
        put(name);
    }
    // A person's own file, and a check that another process is doing.
    put("checking-account.sqlite");
    put("checking-account.lock");
    let running = fs::File::open(backups.join("checking-2-0.lock")).unwrap();
    running.lock().unwrap();

    let there = || {
        let mut names: Vec<_> = fs::read_dir(&backups)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|n| !n.starts_with("book-"))
            .collect();
        names.sort();
        names
    };
    drop(Book::open(&path).unwrap());
    let mut kept = left("2").to_vec();
    kept.extend(["checking-account.lock", "checking-account.sqlite"].map(String::from));
    kept.sort();
    assert_eq!(there(), kept);
    assert_eq!(backup::list(&backups).unwrap().len(), 1);

    drop(running);
    drop(Book::open(&path).unwrap());
    assert_eq!(
        there(),
        ["checking-account.lock", "checking-account.sqlite"]
    );
}

#[cfg(unix)]
#[test]
fn old_changes_are_found_beside_the_file_a_link_leads_to() {
    let dir = scratch("link");
    let real = dir.join("real.sqlite");
    old_book(&real);
    let other = dir.join("other.sqlite");
    fs::copy(&real, &other).unwrap();
    crash(&real, old_edit(&real, &["Mine"]));
    add(&mut Book::open(&other).unwrap(), "Theirs");
    fs::rename(&other, &real).unwrap();
    let link = dir.join("book.sqlite");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let err = Book::open(&link).err().unwrap().to_string();
    assert!(err.contains(wal(&real).to_str().unwrap()), "{err}");
}
