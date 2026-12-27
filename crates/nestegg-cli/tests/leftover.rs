//! A book that was replaced while changes to the old one were still waiting
//! beside it, from each way into it: a command, MCP and the server, which the
//! desktop app runs too.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

fn run(dir: &Path, args: &[&str], input: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_nestegg"))
        .args(args)
        .env("HOME", dir)
        .env("NESTEGG_BOOK", dir.join("book.sqlite"))
        .env("NESTEGG_CONFIG", dir.join("config"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn no_way_in_lays_old_changes_over_a_replaced_book() {
    let dir = std::env::temp_dir().join(format!("nestegg-cli-leftover-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let account = r#"{"name":"Theirs","kind":"asset"}"#;
    let made = run(&dir, &["action", "account.create", account], "");
    assert!(made.status.success());
    // The log of another book, as an older version leaves it.
    let (book, changes) = (dir.join("book.sqlite"), dir.join("book.sqlite-wal"));
    let other = rusqlite::Connection::open(dir.join("other.sqlite")).unwrap();
    other
        .execute_batch("PRAGMA journal_mode = WAL; CREATE TABLE notes (text TEXT);")
        .unwrap();
    let log = std::fs::read(dir.join("other.sqlite-wal")).unwrap();
    std::fs::write(&changes, &log).unwrap();
    let before = std::fs::read(&book).unwrap();

    let query = r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"query","arguments":{"sql":"SELECT 1"}}}"#;
    for (args, input) in [
        (&["balances"][..], ""),
        (&["action", "account.create", account], ""),
        (&["backup"], ""),
        (&["serve", "--port", "0"], ""),
        (&["mcp"], query),
    ] {
        let out = run(&dir, args, &format!("{input}\n"));
        let said = String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).into_owned();
        assert!(said.contains("nothing was changed"), "{args:?}: {said}");
        assert_eq!(std::fs::read(&book).unwrap(), before, "{args:?}");
        assert_eq!(std::fs::read(&changes).unwrap(), log, "{args:?}");
    }

    std::fs::remove_file(&changes).unwrap();
    let out = run(&dir, &["balances"], "");
    assert!(String::from_utf8_lossy(&out.stdout).contains("Theirs"));
    let _ = std::fs::remove_dir_all(&dir);
}
