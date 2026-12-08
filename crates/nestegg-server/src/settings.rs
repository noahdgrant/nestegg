//! `settings.json` in the config folder: Nestegg's own preferences, which
//! people and agents can also edit by hand. Unknown keys are kept.

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde_json::{Map, Value};

pub const FILE: &str = "settings.json";

/// The whole file as an object; empty when there is no file.
pub fn read(config_dir: &Path) -> Result<Map<String, Value>> {
    let path = config_dir.join(FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
    };
    match serde_json::from_str(&text)
        .with_context(|| format!("{} is not valid JSON", path.display()))?
    {
        Value::Object(m) => Ok(m),
        _ => bail!("{} must hold a JSON object", path.display()),
    }
}

fn write(config_dir: &Path, settings: &Map<String, Value>) -> Result<()> {
    let path = config_dir.join(FILE);
    std::fs::create_dir_all(config_dir)?;
    let text = serde_json::to_string_pretty(settings)? + "\n";
    std::fs::write(&path, text).with_context(|| format!("writing {}", path.display()))
}

/// Whether default plugins update by themselves when Nestegg starts:
/// `{"auto_update_defaults": false}` turns it off.
pub fn auto_update(config_dir: &Path) -> Result<bool> {
    match read(config_dir)?.get("auto_update_defaults") {
        None => Ok(true),
        Some(Value::Bool(b)) => Ok(*b),
        Some(other) => bail!("{FILE}: auto_update_defaults must be true or false, got {other}"),
    }
}

/// How many automatic backups of the book to keep: `{"backups_kept": 10}`.
/// 0 turns automatic backups off.
pub fn backups_kept(config_dir: &Path) -> Result<usize> {
    match read(config_dir)?.get("backups_kept") {
        None => Ok(10),
        Some(v) => v
            .as_u64()
            .map(|n| n as usize)
            .with_context(|| format!("{FILE}: backups_kept must be a whole number, got {v}")),
    }
}

/// The book file, when settings.json picks one: `{"book": "/path/to/book.sqlite"}`.
pub fn book(config_dir: &Path) -> Result<Option<std::path::PathBuf>> {
    match read(config_dir)?.get("book") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if !s.trim().is_empty() => {
            let p = std::path::PathBuf::from(s);
            if !p.is_absolute() {
                bail!("{FILE}: book must be a full path, got {s}");
            }
            Ok(Some(p))
        }
        Some(other) => bail!("{FILE}: book must be the path of the book file, got {other}"),
    }
}

/// Keep the book at `path` from now on; the default place clears the setting.
pub fn set_book(config_dir: &Path, path: &Path) -> Result<()> {
    let mut s = read(config_dir)?;
    if crate::paths::default_book().is_ok_and(|d| d == path) {
        s.remove("book");
    } else {
        let text = path
            .to_str()
            .context("the book's path must be valid UTF-8")?;
        s.insert("book".into(), Value::String(text.into()));
    }
    write(config_dir, &s)
}

/// Plugins that are installed but turned off: `{"disabled_plugins": ["id"]}`.
pub fn disabled_plugins(config_dir: &Path) -> Result<BTreeSet<String>> {
    match read(config_dir)?.get("disabled_plugins") {
        None => Ok(BTreeSet::new()),
        Some(Value::Array(ids)) => ids
            .iter()
            .map(|v| match v {
                Value::String(s) => Ok(s.clone()),
                other => bail!("{FILE}: disabled_plugins must list plugin ids, got {other}"),
            })
            .collect(),
        Some(other) => bail!("{FILE}: disabled_plugins must be a list of plugin ids, got {other}"),
    }
}

/// Turn a plugin on or off. Returns whether anything changed.
pub fn set_plugin_enabled(config_dir: &Path, id: &str, enabled: bool) -> Result<bool> {
    if id.is_empty()
        || !id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    {
        bail!("'{id}' is not a plugin id: ids are lowercase letters, digits and -");
    }
    let mut off = disabled_plugins(config_dir)?;
    let changed = if enabled {
        off.remove(id)
    } else {
        off.insert(id.to_string())
    };
    if changed {
        let mut settings = read(config_dir)?;
        if off.is_empty() {
            settings.remove("disabled_plugins");
        } else {
            settings.insert(
                "disabled_plugins".into(),
                off.into_iter().map(Value::String).collect(),
            );
        }
        write(config_dir, &settings)?;
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turning_plugins_off_and_on_keeps_other_settings() {
        let dir = std::env::temp_dir().join(format!("nestegg-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(FILE),
            r#"{"auto_update_defaults": false, "theme": "x"}"#,
        )
        .unwrap();

        assert!(set_plugin_enabled(&dir, "budget", false).unwrap());
        assert!(
            !set_plugin_enabled(&dir, "budget", false).unwrap(),
            "already off"
        );
        assert_eq!(
            disabled_plugins(&dir).unwrap(),
            BTreeSet::from(["budget".to_string()])
        );
        assert!(!auto_update(&dir).unwrap());
        assert_eq!(read(&dir).unwrap()["theme"], "x");

        assert!(set_plugin_enabled(&dir, "budget", true).unwrap());
        assert!(disabled_plugins(&dir).unwrap().is_empty());
        assert!(!read(&dir).unwrap().contains_key("disabled_plugins"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_bad_list_is_an_error() {
        let dir = std::env::temp_dir().join(format!("nestegg-settings-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(FILE), r#"{"disabled_plugins": "budget"}"#).unwrap();
        assert!(
            disabled_plugins(&dir)
                .unwrap_err()
                .to_string()
                .contains("list of plugin ids")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
