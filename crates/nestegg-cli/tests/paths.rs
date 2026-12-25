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
