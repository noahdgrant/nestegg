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

    // Make it a v5 book, from before plugins were renamed (schema v6).
    assert_eq!(latest, 6);
    downgrade_to_v5(&path);
    let (_book, taken) = backup::open_upgrading(&path, &backups).unwrap();
    let taken = taken.expect("backed up before the upgrade");
    assert!(
        taken.to_string_lossy().contains("before-v"),
        "{}",
        taken.display()
    );
}

fn downgrade_to_v5(path: &Path) {
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.execute_batch(
        "ALTER TABLE plugin_data RENAME COLUMN plugin_id TO mod_id;
         ALTER TABLE plugin_data RENAME TO mod_data;
         PRAGMA user_version = 5;",
    )
    .unwrap();
}
