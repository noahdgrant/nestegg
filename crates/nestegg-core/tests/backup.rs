//! Backups: taking them, keeping the newest, and restoring one.

use std::path::{Path, PathBuf};

use nestegg_core::{Action, Book, Ctx, backup};
use serde_json::json;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nestegg-backup-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn add_account(book: &mut Book, name: &str) {
    let action: Action =
        serde_json::from_value(json!({"action": "account.create", "name": name, "kind": "asset"}))
            .unwrap();
    book.apply(&Ctx::user(), action).unwrap();
}

fn account_names(path: &Path) -> Vec<String> {
    let book = Book::open(path).unwrap();
    book.query("SELECT name FROM v_accounts WHERE name != 'Uncategorized' ORDER BY name")
        .unwrap()
        .rows
        .iter()
        .map(|r| r["name"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn a_backup_is_a_complete_book_and_only_the_newest_are_kept() {
    let dir = scratch("rotate");
    let backups = backup::dir_for(&dir.join("book.sqlite"));
    let mut book = Book::open(dir.join("book.sqlite")).unwrap();
    add_account(&mut book, "Checking");

    let mut taken = Vec::new();
    for _ in 0..4 {
        taken.push(backup::take(&book, &backups, None).unwrap());
    }
    // Same second: names stay unique and still sort in the order taken.
    let listed: Vec<_> = backup::list(&backups)
        .unwrap()
        .into_iter()
        .map(|b| b.path)
        .collect();
    assert_eq!(listed, taken);

    let gone = backup::prune(&backups, 2).unwrap();
    assert_eq!(gone, taken[..2]);
    let left: Vec<_> = backup::list(&backups)
        .unwrap()
        .into_iter()
        .map(|b| b.path)
        .collect();
    assert_eq!(left, taken[2..]);

    // Writing to the book after a backup doesn't change the backup.
    add_account(&mut book, "Savings");
    assert_eq!(account_names(&taken[3]), ["Checking"]);
}

#[test]
fn restoring_replaces_the_book_and_backs_up_the_current_one_first() {
    let dir = scratch("restore");
    let path = dir.join("book.sqlite");
    let backups = backup::dir_for(&path);
    let mut book = Book::open(&path).unwrap();
    add_account(&mut book, "Checking");
    let old = backup::take(&book, &backups, None).unwrap();
    add_account(&mut book, "Mistake");
    drop(book);

    let safety = backup::restore(&path, &old, &backups).unwrap().unwrap();
    assert_eq!(account_names(&path), ["Checking"]);
    // The book as it was before the restore is kept, so the restore can be undone.
    assert_eq!(account_names(&safety), ["Checking", "Mistake"]);
    assert!(safety.to_string_lossy().contains("before-restore"));
}

#[test]
fn restore_refuses_a_file_that_is_not_a_book_and_leaves_the_book_alone() {
    let dir = scratch("refuse");
    let path = dir.join("book.sqlite");
    let backups = backup::dir_for(&path);
    let mut book = Book::open(&path).unwrap();
    add_account(&mut book, "Checking");
    drop(book);

    let junk = dir.join("notes.txt");
    std::fs::write(&junk, "not a database").unwrap();
    let err = backup::restore(&path, &junk, &backups).unwrap_err();
    assert!(err.to_string().contains("not a Nestegg book"), "{err}");

    let other = dir.join("other.sqlite");
    rusqlite_free_db(&other);
    let err = backup::restore(&path, &other, &backups).unwrap_err();
    assert!(err.to_string().contains("not a Nestegg book"), "{err}");

    assert_eq!(account_names(&path), ["Checking"]);
    assert!(backup::list(&backups).unwrap().is_empty());
}

/// An SQLite file that isn't a Nestegg book.
fn rusqlite_free_db(path: &Path) {
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.execute_batch("CREATE TABLE notes (text TEXT); PRAGMA user_version = 3;")
        .unwrap();
}

#[test]
fn opening_an_old_book_backs_it_up_before_upgrading() {
    let dir = scratch("upgrade");
    let path = dir.join("book.sqlite");
    let backups = backup::dir_for(&path);

    // Up to date: no backup.
    let (book, taken) = backup::open_upgrading(&path, &backups).unwrap();
    assert!(taken.is_none());
    drop(book);
    let (book, taken) = backup::open_upgrading(&path, &backups).unwrap();
    assert!(taken.is_none());
    let latest = book.query("PRAGMA user_version").unwrap().rows[0]["user_version"].clone();
    drop(book);

    // Make it a v6 book, from before currencies had their own decimals.
    assert_eq!(latest, 7);
    downgrade_to_v6(&path);
    let (_book, taken) = backup::open_upgrading(&path, &backups).unwrap();
    let taken = taken.expect("backed up before the upgrade");
    assert!(
        taken.to_string_lossy().contains("before-v"),
        "{}",
        taken.display()
    );
}

fn downgrade_to_v6(path: &Path) {
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.execute_batch(
        "DROP VIEW v_currencies;
         DROP TABLE currencies;
         PRAGMA user_version = 6;",
    )
    .unwrap();
}

// Windows keeps a file that a program has open, so the book is never gone there.
#[cfg(unix)]
#[test]
fn an_open_book_whose_file_was_replaced_takes_no_changes() {
    use nestegg_core::UndoTarget;
    let dir = scratch("replaced");
    let path = dir.join("book.sqlite");
    let mut book = Book::open(&path).unwrap();
    add_account(&mut book, "Checking");
    let saved = backup::take(&book, &backup::dir_for(&path), None).unwrap();
    backup::restore(&path, &saved, &backup::dir_for(&path)).unwrap();

    let action: Action = serde_json::from_value(
        json!({"action": "account.create", "name": "Savings", "kind": "asset"}),
    )
    .unwrap();
    for err in [
        book.apply(&Ctx::user(), action).unwrap_err(),
        book.undo(&Ctx::user(), UndoTarget::Last).unwrap_err(),
    ] {
        let err = err.to_string();
        assert!(err.contains("this change was not saved"), "{err}");
    }

    // Opened again, it is the restored book, and takes changes.
    let mut book = Book::open(&path).unwrap();
    add_account(&mut book, "Savings");
    assert_eq!(account_names(&path), ["Checking", "Savings"]);
}

#[cfg(unix)]
#[test]
fn a_book_opened_through_a_link_takes_no_changes_once_the_link_is_gone_or_replaced() {
    let dir = scratch("link");
    let real = dir.join("real.sqlite");
    let link = dir.join("book.sqlite");
    drop(Book::open(&real).unwrap());
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let mut book = Book::open(&link).unwrap();
    add_account(&mut book, "Checking");
    let saved = backup::take(&book, &backup::dir_for(&link), None).unwrap();

    let refused = |book: &mut Book| {
        let action = json!({"action": "account.create", "name": "Savings", "kind": "asset"});
        let err = book
            .apply(&Ctx::user(), serde_json::from_value(action).unwrap())
            .unwrap_err()
            .to_string();
        assert!(err.contains(link.to_str().unwrap()), "{err}");
        assert!(err.contains("this change was not saved"), "{err}");
    };
    // As a move leaves it: the link is removed and the file it led to stays.
    std::fs::remove_file(&link).unwrap();
    refused(&mut book);
    // As a restore leaves it: a file of its own in the link's place.
    backup::restore(&link, &saved, &backup::dir_for(&link)).unwrap();
    refused(&mut book);
    assert_eq!(account_names(&real), ["Checking"]);
}
