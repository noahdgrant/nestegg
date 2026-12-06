use std::path::Path;

use serde_json::Value;

pub const DEFAULT_LAYOUT: &str = include_str!("../../../layouts/main.json");

/// The layout the shell shows. A broken edit keeps the last good layout and
/// reports the error, so the screen never goes blank.
pub struct LayoutState {
    pub good: Value,
    pub error: Option<String>,
}

impl LayoutState {
    pub fn load(config_dir: &Path) -> Self {
        let mut s = LayoutState {
            good: serde_json::from_str(DEFAULT_LAYOUT).expect("default layout is valid"),
            error: None,
        };
        s.reload(config_dir);
        s
    }

    pub fn reload(&mut self, config_dir: &Path) {
        match read(config_dir) {
            Ok(v) => {
                self.good = v;
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
    }
}

fn read(config_dir: &Path) -> Result<Value, String> {
    let path = config_dir.join("layouts/main.json");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let v: Value = serde_json::from_str(&text).map_err(|e| format!("layouts/main.json: {e}"))?;
    check(&v).map_err(|e| format!("layouts/main.json: {e}"))?;
    Ok(v)
}

/// Shape: {"title"?, "pages": [{"id", "title", "columns"?, "regions": [{"plugin"}]}]}
pub fn check(v: &Value) -> Result<(), String> {
    let pages = v
        .get("pages")
        .and_then(Value::as_array)
        .ok_or("needs a \"pages\" list")?;
    if pages.is_empty() {
        return Err("\"pages\" is empty".into());
    }
    for (i, p) in pages.iter().enumerate() {
        let id = p
            .get("id")
            .and_then(Value::as_str)
            .ok_or(format!("page {i} needs an \"id\""))?;
        p.get("title")
            .and_then(Value::as_str)
            .ok_or(format!("page '{id}' needs a \"title\""))?;
        let regions = p
            .get("regions")
            .and_then(Value::as_array)
            .ok_or(format!("page '{id}' needs a \"regions\" list"))?;
        for (j, r) in regions.iter().enumerate() {
            r.get("plugin")
                .and_then(Value::as_str)
                .ok_or(format!("page '{id}' region {j} needs a \"plugin\""))?;
        }
    }
    Ok(())
}

/// Write the default layout if there is none yet.
pub fn install_default(config_dir: &Path) -> std::io::Result<()> {
    let dir = config_dir.join("layouts");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("main.json");
    if !path.exists() {
        std::fs::write(path, DEFAULT_LAYOUT)?;
    }
    Ok(())
}
