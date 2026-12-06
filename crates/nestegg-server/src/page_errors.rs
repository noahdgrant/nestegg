//! Uncaught errors from plugin pages, kept in a small log next to the book so
//! `nestegg check` can show them to agents.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

const KEEP: usize = 200;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct PageError {
    /// Seconds since the Unix epoch.
    pub at: f64,
    #[serde(rename = "plugin")]
    pub plugin_id: String,
    pub message: String,
}

pub fn log_path(book: &Path) -> PathBuf {
    book.with_file_name("page-errors.jsonl")
}

pub(crate) fn record(book: &Path, plugin_id: &str, message: &str) -> std::io::Result<()> {
    let path = log_path(book);
    let entry = PageError {
        at: now(),
        plugin_id: plugin_id.to_string(),
        message: message.chars().take(2000).collect(),
    };
    let mut entries = read(&path);
    if entries.len() >= KEEP {
        // Keep the newest half and rewrite the file.
        entries.drain(..entries.len() - KEEP / 2);
        entries.push(entry);
        let text: String = entries
            .iter()
            .filter_map(|e| serde_json::to_string(e).ok())
            .map(|l| l + "\n")
            .collect();
        return std::fs::write(&path, text);
    }
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)?;
    writeln!(f, "{}", serde_json::to_string(&entry)?)
}

/// Errors from `plugin_dir`'s page that happened after its files last changed,
/// newest last. Errors from before an edit are assumed fixed by it.
pub fn current(book: &Path, plugin_id: &str, plugin_dir: &Path) -> Vec<PageError> {
    let since = newest_mtime(plugin_dir);
    read(&log_path(book))
        .into_iter()
        .filter(|e| e.plugin_id == plugin_id && e.at > since)
        .collect()
}

/// Every recorded error, oldest first.
pub fn all(book: &Path) -> Vec<PageError> {
    read(&log_path(book))
}

fn read(path: &Path) -> Vec<PageError> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn newest_mtime(dir: &Path) -> f64 {
    let mut newest = 0.0f64;
    let Ok(rd) = std::fs::read_dir(dir) else {
        return newest;
    };
    for e in rd.flatten() {
        let p = e.path();
        let t = if p.is_dir() {
            newest_mtime(&p)
        } else {
            e.metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs_f64())
                .unwrap_or(0.0)
        };
        newest = newest.max(t);
    }
    newest
}
