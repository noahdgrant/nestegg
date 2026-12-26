//! Which book and config folder the command line uses. Each run gets a home
//! folder of its own, or none, so it never reads the person's own settings.

use std::path::{Path, PathBuf};
use std::process::Command;

/// A folder of a test's own, removed when the test ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("nestegg-paths-{name}-{}", std::process::id()));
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

/// Run `nestegg` and return what it printed; it must succeed.
fn nestegg(home: Option<&Path>, args: &[&str]) -> String {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_nestegg"));
    cmd.args(args);
    for name in ["HOME", "USERPROFILE", "NESTEGG_BOOK", "NESTEGG_CONFIG"] {
        cmd.env_remove(name);
    }
    if let Some(home) = home {
        cmd.env("HOME", home);
    }
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn with_nothing_named_the_home_folders_settings_pick_the_book() {
    let dir = Scratch::new("home");
    let config = dir.0.join(".config").join("nestegg");
    std::fs::create_dir_all(&config).unwrap();
    let book = dir.0.join("elsewhere").join("book.sqlite");
    let settings = serde_json::json!({ "book": book }).to_string();
    std::fs::write(config.join("settings.json"), settings).unwrap();

    let out: serde_json::Value =
        serde_json::from_str(&nestegg(Some(&dir.0), &["location"])).unwrap();
    assert_eq!(out["book"], serde_json::json!(book));
}

#[test]
fn a_command_on_a_named_book_needs_no_home_folder() {
    let dir = Scratch::new("no-home");
    let book = dir.0.join("book.sqlite");
    assert_eq!(
        nestegg(None, &["--book", book.to_str().unwrap(), "backups"]).trim(),
        "[]"
    );
}

#[test]
fn a_command_on_the_config_folder_does_not_read_which_book() {
    let dir = Scratch::new("config-only");
    // Not a full path, which every command that needs the book refuses.
    std::fs::write(dir.0.join("settings.json"), r#"{"book": "book.sqlite"}"#).unwrap();
    nestegg(None, &["--config", dir.0.to_str().unwrap(), "update"]);
}

/// A child process, ended when the test ends.
struct Running(std::process::Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Run `nestegg serve` until it answers a request, which it does once it has
/// written what it writes at the start.
fn serve_until_ready(home: &Path, args: &[&str]) {
    use std::io::{BufRead, BufReader, Read, Write};
    let free = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = free.local_addr().unwrap().port();
    drop(free);
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_nestegg"));
    cmd.args(args).args(["serve", "--port", &port.to_string()]);
    for name in ["USERPROFILE", "NESTEGG_BOOK", "NESTEGG_CONFIG"] {
        cmd.env_remove(name);
    }
    cmd.env("HOME", home).stdout(std::process::Stdio::piped());
    let mut server = Running(cmd.spawn().unwrap());

    // The line is printed once the port is taken.
    let mut line = String::new();
    BufReader::new(server.0.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    assert!(line.contains("Nestegg is running"), "{line:?}");
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(
        s,
        "GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut page = String::new();
    s.read_to_string(&mut page).unwrap();
    assert!(page.starts_with("HTTP/1.1 200"), "{page}");
}

#[test]
fn a_run_on_a_named_book_leaves_the_usual_guide_alone() {
    let dir = Scratch::new("usual-guide");
    let agents = dir.0.join(".config").join("nestegg").join("AGENTS.md");
    let usual = dir
        .0
        .join(".local")
        .join("share")
        .join("nestegg")
        .join("book.sqlite");
    let named = dir.0.join("named.sqlite");
    let named = named.to_str().unwrap();

    serve_until_ready(&dir.0, &[]);
    let before = std::fs::read_to_string(&agents).unwrap();
    assert!(before.contains(usual.to_str().unwrap()), "{before}");

    serve_until_ready(&dir.0, &["--book", named]);
    assert_eq!(std::fs::read_to_string(&agents).unwrap(), before);

    // The guide printed is about the run it was asked in.
    let printed = nestegg(Some(&dir.0), &["--book", named, "guide"]);
    assert!(printed.contains(named), "{printed}");
    assert_eq!(std::fs::read_to_string(&agents).unwrap(), before);
}

#[test]
fn a_named_config_folder_gets_a_guide_to_the_named_book() {
    let dir = Scratch::new("named-guide");
    let config = dir.0.join("config");
    let book = dir.0.join("named.sqlite");
    let named = [
        "--book",
        book.to_str().unwrap(),
        "--config",
        config.to_str().unwrap(),
    ];
    serve_until_ready(&dir.0, &named);
    let text = std::fs::read_to_string(config.join("AGENTS.md")).unwrap();
    assert!(text.contains(book.to_str().unwrap()), "{text}");
}
