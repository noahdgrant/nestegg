//! A server started on a named book stays on it, whatever changes in the
//! config folder, and refuses to move it. A server with no book named follows
//! settings.json, and the choice of book and folder from the environment.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use nestegg_core::Book;
use nestegg_server::paths::Chosen;
use nestegg_server::{Config, serve_on};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// A folder of a test's own, removed when the test ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("nestegg-named-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// One HTTP request to the server, answered as (status, body).
async fn http(port: u16, method: &str, path: &str, token: &str, body: &str) -> (u16, String) {
    let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nx-nestegg-token: {token}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    s.write_all(req.as_bytes()).await.unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).await.unwrap();
    let status = out.split(' ').nth(1).unwrap().parse().unwrap();
    let body = out.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
    (status, body)
}

async fn token(port: u16) -> String {
    let (_, page) = http(port, "GET", "/", "", "").await;

    // The shell page carries the token as a 48-character hex string.
    let hex: Vec<char> = page.chars().collect();
    hex.windows(48)
        .find(|w| w.iter().all(|c| c.is_ascii_hexdigit()))
        .map(|w| w.iter().collect())
        .expect("token in the shell page")
}

struct Running {
    port: u16,
    token: String,
    task: tokio::task::JoinHandle<anyhow::Result<()>>,
}

async fn start(book: &Path, config_dir: &Path, book_named: bool) -> Running {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let cfg = Config {
        book: book.to_path_buf(),
        config_dir: config_dir.to_path_buf(),
        port,
        book_named,
    };
    let task = tokio::spawn(serve_on(cfg, listener));
    let token = token(port).await;
    Running { port, token, task }
}

async fn book_in_use(r: &Running) -> String {
    let (status, body) = http(r.port, "GET", "/api/book/location", &r.token, "").await;
    assert_eq!(status, 200, "{body}");
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    v["book"].as_str().unwrap().to_string()
}

/// Two books and a config folder, in a folder of their own.
fn two_books(name: &str) -> (Scratch, PathBuf, PathBuf, PathBuf) {
    let dir = Scratch::new(name);
    let (mine, usual) = (dir.0.join("mine.sqlite"), dir.0.join("usual.sqlite"));
    drop(Book::open(&mine).unwrap());
    drop(Book::open(&usual).unwrap());
    let config = dir.0.join("config");
    std::fs::create_dir_all(&config).unwrap();
    (dir, mine, usual, config)
}

/// Make settings.json pick `book`, in one step, so the server never reads half
/// a file.
fn point_settings_at(config: &Path, book: &Path) {
    let json = serde_json::json!({ "book": book });
    let new = config.with_extension("new-settings");
    std::fs::write(&new, json.to_string()).unwrap();
    std::fs::rename(&new, config.join("settings.json")).unwrap();
}

/// Point the settings at `book`, and return once the server says it has taken
/// the change in.
async fn point_settings_and_wait(r: &Running, config: &Path, book: &Path) {
    let mut s = tokio::net::TcpStream::connect(("127.0.0.1", r.port))
        .await
        .unwrap();
    let req = format!(
        "GET /api/events?token={} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n\r\n",
        r.token, r.port
    );
    s.write_all(req.as_bytes()).await.unwrap();
    let mut got = String::new();
    let mut buf = [0u8; 4096];
    let mut pointed = false;
    let reloaded = async {
        loop {
            let n = s.read(&mut buf).await.unwrap();
            assert!(n > 0, "the events ended: {got}");
            got.push_str(&String::from_utf8_lossy(&buf[..n]));

            // The answer's head means that the server is sending us events.
            if !pointed && got.contains("\r\n\r\n") {
                assert!(got.starts_with("HTTP/1.1 200"), "{got}");
                point_settings_at(config, book);
                pointed = true;
            }
            if pointed && got.contains(r#""reload""#) {
                break;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(60), reloaded)
        .await
        .expect("the server reloads after a change of settings.json");
}

#[tokio::test]
async fn a_named_book_stays_when_the_config_folder_changes() {
    let (_dir, mine, usual, config) = two_books("stays");
    let r = start(&mine, &config, true).await;
    assert_eq!(book_in_use(&r).await, mine.display().to_string());

    // The settings now pick another book, as when a plugin is turned off and
    // the default book exists.
    point_settings_and_wait(&r, &config, &usual).await;
    assert_eq!(book_in_use(&r).await, mine.display().to_string());
    r.task.abort();
}

#[tokio::test]
async fn a_named_book_is_not_moved_from_settings() {
    let (dir, mine, _usual, config) = two_books("move");
    let r = start(&mine, &config, true).await;
    let folder = dir.0.join("target");
    std::fs::create_dir_all(&folder).unwrap();
    for dry_run in [true, false] {
        let body = serde_json::json!({ "folder": folder, "dry_run": dry_run }).to_string();
        let (status, text) = http(r.port, "POST", "/api/book/location", &r.token, &body).await;
        assert_eq!(status, 400, "{text}");
        assert!(text.contains("leave it out to move the book"), "{text}");
    }
    assert!(!config.join("settings.json").exists());
    assert!(!folder.join("book.sqlite").exists());
    assert_eq!(book_in_use(&r).await, mine.display().to_string());
    r.task.abort();
}

async fn add_account(r: &Running, name: &str) -> (u16, String) {
    let body = serde_json::json!({ "accounts": [{ "name": name, "kind": "asset" }] }).to_string();
    http(r.port, "POST", "/api/setup/accounts", &r.token, &body).await
}

// Windows keeps a file that a program has open, so the book is never gone there.
#[cfg(unix)]
#[tokio::test]
async fn a_named_book_moved_elsewhere_takes_no_more_edits() {
    let (dir, _mine, usual, config) = two_books("moved");
    point_settings_at(&config, &usual);
    let named = start(&usual, &dir.0.join("other-config"), true).await;
    let (status, text) = add_account(&named, "Before").await;
    assert_eq!(status, 200, "{text}");

    let mover = start(&usual, &config, false).await;
    let folder = dir.0.join("target");
    let body = serde_json::json!({ "folder": folder }).to_string();
    let (status, text) = http(
        mover.port,
        "POST",
        "/api/book/location",
        &mover.token,
        &body,
    )
    .await;
    assert_eq!(status, 200, "{text}");
    assert!(!usual.exists());

    let (status, text) = add_account(&named, "Lost").await;
    assert_eq!(status, 400, "{text}");
    assert!(text.contains("this change was not saved"), "{text}");
    assert!(text.contains(usual.to_str().unwrap()), "{text}");

    // The server that moved the book still takes edits.
    let (status, text) = add_account(&mover, "After").await;
    assert_eq!(status, 200, "{text}");
    named.task.abort();
    mover.task.abort();
}

#[tokio::test]
async fn a_book_not_named_follows_the_setting() {
    let (_dir, mine, usual, config) = two_books("follows");
    let r = start(&mine, &config, false).await;
    point_settings_and_wait(&r, &config, &usual).await;
    assert_eq!(book_in_use(&r).await, usual.display().to_string());
    r.task.abort();
}

fn env<'a>(vars: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<OsString> + 'a {
    move |name| {
        vars.iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| OsString::from(v))
    }
}

#[test]
fn the_variables_pick_the_book_and_the_folder() {
    let c = Chosen::from_env(env(&[
        ("NESTEGG_BOOK", "/tmp/dev.sqlite"),
        ("NESTEGG_CONFIG", "/tmp/dev-config"),
    ]))
    .unwrap();
    assert_eq!(c.book, Path::new("/tmp/dev.sqlite"));
    assert_eq!(c.config_dir, Path::new("/tmp/dev-config"));
    assert!(c.book_named && c.config_named);
    assert!(c.notice().unwrap().contains("NOT YOUR USUAL BOOK"));
}

#[test]
fn only_a_folder_named_says_settings_not_book() {
    let (_dir, _mine, other, config) = two_books("only-config");
    point_settings_at(&config, &other);
    let c = Chosen::from_env(env(&[("NESTEGG_CONFIG", config.to_str().unwrap())])).unwrap();
    assert_eq!(c.book, other, "the folder's settings.json picks the book");
    assert!(!c.book_named);
    let notice = c.notice().unwrap();
    assert!(notice.contains("USUAL SETTINGS"), "{notice}");
    assert!(!notice.contains("USUAL BOOK"), "{notice}");
}

#[test]
fn an_empty_variable_is_an_error() {
    for vars in [
        &[("NESTEGG_BOOK", "")][..],
        &[("NESTEGG_CONFIG", "")][..],
        &[("NESTEGG_BOOK", ""), ("NESTEGG_CONFIG", "")][..],
    ] {
        let err = Chosen::from_env(env(vars)).unwrap_err().to_string();
        assert!(err.contains("set but empty"), "{err}");
    }
}

// The choice itself would read the settings of whoever runs the tests.
#[test]
fn the_usual_book_and_settings_need_no_notice() {
    let c = Chosen {
        book: "/home/me/book.sqlite".into(),
        config_dir: "/home/me/config".into(),
        book_named: false,
        config_named: false,
    };
    assert_eq!(c.notice(), None);
}
