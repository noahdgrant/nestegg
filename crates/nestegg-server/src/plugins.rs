//! The list of installed plugins, for `nestegg plugins` and the app's
//! Plugins pane: every plugin folder, on, off or failed to load.

use std::path::Path;

use nestegg_plugins::{DEFAULT_PLUGINS, Host, Manifest};
use serde_json::{Value, json};

fn entry(m: &Manifest, status: &str, plugins_dir: &Path) -> Value {
    json!({
        "id": m.id,
        "name": m.name,
        "version": m.version,
        "description": m.description,
        "status": status,
        "default": DEFAULT_PLUGINS.iter().any(|(id, _)| *id == m.id),
        "kinds": m.kinds,
        "ui": m.ui.is_some(),
        "events": m.events,
        "actions": m.permissions.actions,
        "views": m.views.keys().map(|v| m.view_name(v)).collect::<Vec<_>>(),
        "commands": m.commands.keys().collect::<Vec<_>>(),
        "dir": plugins_dir.join(&m.id),
    })
}

/// Every installed plugin, sorted by id. `status` is `on`, `off` or
/// `failed` (with `error`); a plugin that loaded but has a problem, such as
/// a view missing columns, is `on` with `warnings`.
pub fn list(host: &Host, plugins_dir: &Path) -> Vec<Value> {
    let mut out: Vec<Value> = host
        .plugins()
        .map(|p| {
            let mut v = entry(&p.manifest, "on", plugins_dir);
            let warnings: Vec<&str> = host
                .problems
                .iter()
                .filter(|x| x.plugin_id == p.manifest.id)
                .map(|x| x.message.as_str())
                .collect();
            if !warnings.is_empty() {
                v["warnings"] = json!(warnings);
            }
            v
        })
        .collect();
    out.extend(host.turned_off.iter().map(|m| entry(m, "off", plugins_dir)));
    for p in &host.problems {
        if out.iter().any(|v| v["id"] == p.plugin_id) {
            continue;
        }
        out.push(json!({
            "id": p.plugin_id,
            "name": p.plugin_id,
            "status": "failed",
            "error": p.message,
            "default": DEFAULT_PLUGINS.iter().any(|(id, _)| *id == p.plugin_id),
            "dir": plugins_dir.join(&p.plugin_id),
        }));
    }
    out.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    out
}
