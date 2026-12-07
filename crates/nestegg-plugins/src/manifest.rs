use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// `manifest.json` in a plugin's folder.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Manifest {
    /// Lowercase letters, digits and `-`. Also the folder name.
    pub id: String,
    pub name: String,
    #[serde(default = "default_version")]
    pub version: String,
    #[serde(default)]
    pub description: String,
    /// What the plugin does: `parser`, `classifier`, `job`, `command`.
    #[serde(default)]
    pub kinds: Vec<String>,
    /// Script to run in the sandbox, relative to the plugin folder. Defaults to
    /// `main.js` when that file exists.
    #[serde(default)]
    pub entry: Option<String>,
    /// HTML page for the plugin's UI, shown in a sandboxed frame. Plugins with a UI
    /// can be placed in layouts.
    #[serde(default)]
    pub ui: Option<String>,
    #[serde(default)]
    pub permissions: Permissions,
    /// Events the plugin's `onEvent` receives.
    #[serde(default)]
    pub events: Vec<String>,
    /// Read-only views the plugin publishes: name -> SELECT, or the name of a
    /// `.sql` file in the plugin folder holding the SELECT. The view is created
    /// as `<id>_<name>` with `-` replaced by `_`.
    #[serde(default)]
    pub views: BTreeMap<String, String>,
    /// Interfaces this plugin implements: interface -> one of its `views`.
    /// The host combines every provider into the view `i_<interface>`.
    #[serde(default)]
    pub provides: BTreeMap<String, String>,
    /// Interfaces this plugin reads, with the columns it needs. Guarantees that
    /// `i_<interface>` exists (empty when nothing provides it) and that every
    /// provider has these columns.
    #[serde(default)]
    pub uses: BTreeMap<String, Vec<String>>,
    /// What each of the plugin's commands takes and does, shown in the agent
    /// guide: command name -> description.
    #[serde(default)]
    pub commands: BTreeMap<String, String>,
    /// Version of how the plugin stores its documents. Raise it when main.js
    /// changes that, and upgrade older data in `plugin.migrate(from, to)`; the
    /// host runs it when the plugin loads.
    #[serde(default)]
    pub data_version: u32,
}

/// Lowercase letters, digits and `_`: safe as part of an SQL identifier.
pub(crate) fn is_ident(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Permissions {
    /// Core actions the plugin may call. Writing its own data needs no permission.
    #[serde(default)]
    pub actions: Vec<String>,
}

fn default_version() -> String {
    "0.1.0".into()
}

pub const KINDS: &[&str] = &["parser", "classifier", "job", "command", "view"];
pub const EVENTS: &[&str] = &[
    "transaction.imported",
    "transaction.changed",
    "import.completed",
];

impl Manifest {
    pub fn view_name(&self, name: &str) -> String {
        format!("{}_{}", self.id.replace('-', "_"), name)
    }

    /// Problems that stop the plugin from loading.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        let id_ok = !self.id.is_empty()
            && self
                .id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if !id_ok {
            out.push(format!(
                "id '{}' must be lowercase letters, digits and -",
                self.id
            ));
        }
        if self.kinds.iter().any(|k| k == "view") && self.ui.is_none() {
            out.push("kind 'view' needs a \"ui\" page".into());
        }
        if let Some(ui) = &self.ui
            && (ui.contains("..") || ui.starts_with('/'))
        {
            out.push(format!("ui '{ui}' must be a file inside the plugin folder"));
        }
        if self.id == "i" {
            out.push("id 'i' is reserved for interface views".into());
        }
        for name in self.views.keys() {
            if !is_ident(name) {
                out.push(format!(
                    "view name '{name}' must be lowercase letters, digits and _"
                ));
            }
        }
        for (iface, view) in &self.provides {
            if !is_ident(iface) {
                out.push(format!(
                    "interface '{iface}' must be lowercase letters, digits and _"
                ));
            }
            if !self.views.contains_key(view) {
                out.push(format!(
                    "provides '{iface}' with view '{view}', which is not in views"
                ));
            }
        }
        for (iface, cols) in &self.uses {
            if !is_ident(iface) {
                out.push(format!(
                    "interface '{iface}' must be lowercase letters, digits and _"
                ));
            }
            if cols.is_empty() {
                out.push(format!("uses '{iface}' must list the columns it needs"));
            }
            for c in cols {
                if !is_ident(c) {
                    out.push(format!(
                        "column '{c}' in uses '{iface}' must be lowercase letters, digits and _"
                    ));
                }
            }
        }
        for k in &self.kinds {
            if !KINDS.contains(&k.as_str()) {
                out.push(format!("unknown kind '{k}' (known: {})", KINDS.join(", ")));
            }
        }
        for e in &self.events {
            if !EVENTS.contains(&e.as_str()) {
                out.push(format!(
                    "unknown event '{e}' (known: {})",
                    EVENTS.join(", ")
                ));
            }
        }
        for a in &self.permissions.actions {
            if !nestegg_core::Action::NAMES.contains(&a.as_str()) {
                out.push(format!("unknown action '{a}' in permissions"));
            }
            if a.starts_with("plugin.data.") {
                out.push(format!(
                    "'{a}' is not needed: use nestegg.db for the plugin's own data"
                ));
            }
        }
        out
    }
}
