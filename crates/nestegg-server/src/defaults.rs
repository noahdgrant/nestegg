//! Installing and updating the default plugins and the default layout's pages.
//!
//! `.nestegg-defaults.json` in the config folder records what Nestegg wrote:
//! a hash of every file of every default plugin, and the default pages it added
//! to the layout. With it, an update can tell a plugin nobody touched (safe to
//! replace with the new version) from one a person or agent edited (kept, and
//! reported), and a plugin or page someone removed (left removed) from one that
//! is new in this version (installed).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use nestegg_plugins::DEFAULT_PLUGINS;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::layout::DEFAULT_LAYOUT;

pub const RECORD: &str = ".nestegg-defaults.json";

type Files = BTreeMap<String, String>; // file name -> hash

#[derive(Default, Serialize, Deserialize)]
struct Record {
    #[serde(default, alias = "mods")]
    plugins: BTreeMap<String, Files>,
    #[serde(default)]
    pages: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// Install default plugins Nestegg never installed here, and the layout if
    /// there is none. Nothing that exists is changed.
    Install,
    /// Also replace default plugins nobody edited with this version's, and add
    /// this version's new default pages to the layout.
    Update,
}

#[derive(Default, Serialize, Debug)]
pub struct Report {
    pub installed: Vec<String>,
    pub updated: Vec<String>,
    /// Default plugins left as they are, with the reason.
    pub kept: Vec<Kept>,
    pub pages_added: Vec<String>,
    /// Where `--force` saved the replaced copies.
    pub backups: Vec<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layout_error: Option<String>,
}

#[derive(Serialize, Debug)]
pub struct Kept {
    #[serde(rename = "plugin")]
    pub plugin_id: String,
    pub reason: String,
}

impl Report {
    /// One line per change, for startup messages.
    pub fn changes(&self) -> Vec<String> {
        let mut out = Vec::new();
        out.extend(
            self.installed
                .iter()
                .map(|m| format!("installed default plugin {m}")),
        );
        out.extend(
            self.updated
                .iter()
                .map(|m| format!("updated default plugin {m}")),
        );
        out.extend(
            self.pages_added
                .iter()
                .map(|p| format!("added page {p} to the layout")),
        );
        out
    }
}

/// What Nestegg does at startup: an update, or only installs when
/// `auto_update_defaults` is off.
pub fn on_start(config_dir: &Path) -> Result<Report> {
    rename_mods_to_plugins(config_dir)?;
    let mode = if crate::settings::auto_update(config_dir)? {
        Mode::Update
    } else {
        Mode::Install
    };
    update(config_dir, mode, &[])
}

/// Plugins used to be called mods: move a `mods/` folder to `plugins/` and
/// rename `"mod"` to `"plugin"` in layout regions. Runs once; afterwards
/// there's nothing to rename.
fn rename_mods_to_plugins(config_dir: &Path) -> Result<()> {
    let (old, new) = (config_dir.join("mods"), config_dir.join("plugins"));
    if old.is_dir() && !new.exists() {
        std::fs::rename(&old, &new)
            .with_context(|| format!("renaming {} to {}", old.display(), new.display()))?;
    }
    let Ok(entries) = std::fs::read_dir(config_dir.join("layouts")) else {
        return Ok(());
    };
    for path in entries.filter_map(|e| e.ok()).map(|e| e.path()) {
        if path.extension().is_none_or(|x| x != "json") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(mut layout) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        let mut renamed = false;
        let regions = layout["pages"]
            .as_array_mut()
            .into_iter()
            .flatten()
            .filter_map(|p| p["regions"].as_array_mut());
        for region in regions.flatten().filter_map(|r| r.as_object_mut()) {
            if !region.contains_key("plugin")
                && let Some(id) = region.remove("mod")
            {
                region.insert("plugin".into(), id);
                renamed = true;
            }
        }
        if renamed {
            std::fs::write(&path, serde_json::to_string_pretty(&layout)? + "\n")
                .with_context(|| format!("writing {}", path.display()))?;
        }
    }
    Ok(())
}

/// Install or update default plugins and pages. `force` names edited or removed
/// default plugins to replace with this version's; the old folder is backed up.
pub fn update(config_dir: &Path, mode: Mode, force: &[String]) -> Result<Report> {
    for id in force {
        if !DEFAULT_PLUGINS.iter().any(|(m, _)| m == id) {
            let names: Vec<&str> = DEFAULT_PLUGINS.iter().map(|(m, _)| *m).collect();
            bail!(
                "{id} is not a default plugin; default plugins: {}",
                names.join(", ")
            );
        }
    }
    let plugins_dir = config_dir.join("plugins");
    std::fs::create_dir_all(&plugins_dir)
        .with_context(|| format!("creating {}", plugins_dir.display()))?;
    let record_path = config_dir.join(RECORD);
    let mut record: Record = match std::fs::read_to_string(&record_path) {
        Ok(t) => serde_json::from_str(&t).unwrap_or_default(),
        Err(_) => Record::default(),
    };
    let mut report = Report::default();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    for (id, files) in DEFAULT_PLUGINS {
        let id = id.to_string();
        let new: Files = files
            .iter()
            .map(|(n, c)| (n.to_string(), hash(c.as_bytes())))
            .collect();
        let dir = plugins_dir.join(&id);
        let forced = force.contains(&id);
        let recorded = record.plugins.get(&id).cloned();

        if !dir.exists() {
            if recorded.is_some() && !forced {
                if mode == Mode::Update {
                    report.kept.push(Kept {
                        plugin_id: id.clone(),
                        reason: format!("removed; `nestegg update --force {id}` puts it back"),
                    });
                }
                continue;
            }
            write_plugin(&dir, files)?;
            record.plugins.insert(id.clone(), new);
            report.installed.push(id);
            continue;
        }

        let disk = read_hashes(&dir)?;
        if disk == new {
            record.plugins.insert(id, new);
            continue;
        }
        if forced {
            let backup = config_dir.join("backups").join(stamp.to_string()).join(&id);
            copy_dir(&dir, &backup)?;
            std::fs::remove_dir_all(&dir).with_context(|| format!("removing {}", dir.display()))?;
            write_plugin(&dir, files)?;
            record.plugins.insert(id.clone(), new);
            report.backups.push(backup);
            report.updated.push(id);
            continue;
        }
        if mode == Mode::Install {
            continue;
        }
        if recorded.as_ref() == Some(&disk)
            && let Some((installed, ours)) = newer_installed(&dir, files)
        {
            // An older Nestegg (another install, a stale build) must not
            // replace a newer default plugin with its own copy.
            report.kept.push(Kept {
                plugin_id: id.clone(),
                reason: format!(
                    "version {installed} is newer than this Nestegg's {ours}; update Nestegg"
                ),
            });
        } else if recorded.as_ref() == Some(&disk) {
            // Nobody changed what we wrote: replace it with this version.
            for name in disk.keys().filter(|n| !new.contains_key(*n)) {
                std::fs::remove_file(dir.join(name))?;
            }
            write_plugin(&dir, files)?;
            record.plugins.insert(id.clone(), new);
            report.updated.push(id);
        } else {
            let why = if recorded.is_some() {
                "edited"
            } else {
                "differs from this version's default"
            };
            report.kept.push(Kept {
                plugin_id: id.clone(),
                reason: format!(
                    "{why}; `nestegg update --force {id}` replaces it and backs up your copy"
                ),
            });
        }
    }

    pages(config_dir, &plugins_dir, mode, &mut record, &mut report)?;

    let text = serde_json::to_string_pretty(&record)? + "\n";
    if std::fs::read_to_string(&record_path).ok().as_deref() != Some(text.as_str()) {
        std::fs::write(&record_path, text)
            .with_context(|| format!("writing {}", record_path.display()))?;
    }
    Ok(report)
}

fn pages(
    config_dir: &Path,
    plugins_dir: &Path,
    mode: Mode,
    record: &mut Record,
    report: &mut Report,
) -> Result<()> {
    let dir = config_dir.join("layouts");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("main.json");
    let defaults: Value = serde_json::from_str(DEFAULT_LAYOUT).expect("default layout is valid");
    let default_pages = defaults["pages"].as_array().cloned().unwrap_or_default();
    let page_id = |p: &Value| p["id"].as_str().unwrap_or_default().to_string();

    if !path.exists() {
        std::fs::write(&path, DEFAULT_LAYOUT)?;
        for p in &default_pages {
            let id = page_id(p);
            if !record.pages.contains(&id) {
                record.pages.push(id);
            }
        }
        return Ok(());
    }
    if mode == Mode::Install {
        return Ok(());
    }
    let mut layout: Value = match std::fs::read_to_string(&path)
        .map_err(|e| e.to_string())
        .and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string()))
    {
        Ok(v) => v,
        Err(e) => {
            report.layout_error =
                Some(format!("{}: {e}; new pages were not added", path.display()));
            return Ok(());
        }
    };
    let Some(user_pages) = layout.get_mut("pages").and_then(Value::as_array_mut) else {
        report.layout_error = Some(format!(
            "{} has no pages list; new pages were not added",
            path.display()
        ));
        return Ok(());
    };
    let mut changed = false;
    for p in &default_pages {
        let id = page_id(p);
        if record.pages.contains(&id) {
            continue; // added before; if it's gone, someone removed it
        }
        if user_pages.iter().any(|u| page_id(u) == id) {
            record.pages.push(id);
            continue;
        }
        let plugins_present = p["regions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| r["plugin"].as_str())
            .all(|m| plugins_dir.join(m).is_dir());
        if plugins_present {
            user_pages.push(p.clone());
            record.pages.push(id.clone());
            report.pages_added.push(id);
            changed = true;
        }
    }
    if changed {
        std::fs::write(&path, serde_json::to_string_pretty(&layout)? + "\n")?;
    }
    Ok(())
}

fn write_plugin(dir: &Path, files: &[(&str, &str)]) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    for (name, contents) in files {
        let path = dir.join(name);
        if std::fs::read_to_string(&path).ok().as_deref() != Some(*contents) {
            std::fs::write(&path, contents)
                .with_context(|| format!("writing {}", path.display()))?;
        }
    }
    Ok(())
}

/// Hashes of a plugin folder's files. A subfolder counts as an edit, since no
/// default plugin has one.
fn read_hashes(dir: &Path) -> Result<Files> {
    let mut out = Files::new();
    for entry in std::fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.file_type()?.is_dir() {
            out.insert(format!("{name}/"), String::new());
        } else {
            out.insert(name, hash(&std::fs::read(entry.path())?));
        }
    }
    Ok(out)
}

fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to).with_context(|| format!("creating {}", to.display()))?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

/// FNV-1a: only for telling files apart, not for security.
/// The installed plugin's version and this build's, when the installed one
/// is newer. Versions are compared as dot-separated numbers.
fn newer_installed(dir: &Path, files: &[(&str, &str)]) -> Option<(String, String)> {
    let version = |text: &str| -> Option<String> {
        let v: Value = serde_json::from_str(text).ok()?;
        v["version"].as_str().map(str::to_string)
    };
    let installed = version(&std::fs::read_to_string(dir.join("manifest.json")).ok()?)?;
    let ours = version(files.iter().find(|(n, _)| *n == "manifest.json")?.1)?;
    let parts = |v: &str| -> Vec<u64> { v.split('.').map(|p| p.parse().unwrap_or(0)).collect() };
    (parts(&installed) > parts(&ours)).then_some((installed, ours))
}

fn hash(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);
    impl Dir {
        fn new(name: &str) -> Self {
            static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let p = std::env::temp_dir().join(format!(
                "nestegg-defaults-{name}-{}-{n}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&p);
            Dir(p)
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn record(dir: &Path) -> Record {
        serde_json::from_str(&std::fs::read_to_string(dir.join(RECORD)).unwrap()).unwrap()
    }
    fn save(dir: &Path, r: &Record) {
        std::fs::write(dir.join(RECORD), serde_json::to_string(r).unwrap()).unwrap();
    }
    fn page_ids(dir: &Path) -> Vec<String> {
        let v: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("layouts/main.json")).unwrap())
                .unwrap();
        v["pages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["id"].as_str().unwrap().to_string())
            .collect()
    }
    fn default_file(id: &str, name: &str) -> &'static str {
        DEFAULT_PLUGINS
            .iter()
            .find(|(m, _)| *m == id)
            .unwrap()
            .1
            .iter()
            .find(|(n, _)| *n == name)
            .unwrap()
            .1
    }
    /// Pretend an older version of `id` was installed: its main file differs
    /// and it had an extra file, and the record says that's what we wrote.
    fn install_old_version(dir: &Path, id: &str, file: &str) {
        let m = dir.join("plugins").join(id);
        std::fs::write(m.join(file), "// old version\n").unwrap();
        std::fs::write(m.join("old.js"), "// gone in this version\n").unwrap();
        let mut r = record(dir);
        let files = r.plugins.get_mut(id).unwrap();
        files.insert(file.into(), hash(b"// old version\n"));
        files.insert("old.js".into(), hash(b"// gone in this version\n"));
        save(dir, &r);
    }

    #[test]
    fn fresh_install_then_nothing_to_do() {
        let d = Dir::new("fresh");
        let r = on_start(&d.0).unwrap();
        assert_eq!(r.installed.len(), DEFAULT_PLUGINS.len());
        assert!(
            r.pages_added.is_empty(),
            "the layout is new, so its pages aren't 'added'"
        );
        assert_eq!(
            page_ids(&d.0),
            [
                "accounts",
                "review",
                "journal",
                "budget",
                "spending",
                "investments",
                "goals",
                "rates"
            ]
        );
        assert_eq!(record(&d.0).pages.len(), 8);
        let again = on_start(&d.0).unwrap();
        assert!(
            again.changes().is_empty() && again.kept.is_empty(),
            "{again:?}"
        );
    }

    #[test]
    fn untouched_plugins_update_and_edited_ones_are_kept_until_forced() {
        let d = Dir::new("update");
        on_start(&d.0).unwrap();
        install_old_version(&d.0, "budget", "main.js");
        install_old_version(&d.0, "spending-chart", "chart.js");
        // Someone edits the spending chart after it was installed.
        std::fs::write(d.0.join("plugins/spending-chart/chart.js"), "// mine\n").unwrap();

        let r = on_start(&d.0).unwrap();
        assert_eq!(r.updated, ["budget"]);
        assert_eq!(
            std::fs::read_to_string(d.0.join("plugins/budget/main.js")).unwrap(),
            default_file("budget", "main.js")
        );
        assert!(
            !d.0.join("plugins/budget/old.js").exists(),
            "files dropped from the default are removed"
        );
        assert_eq!(r.kept.len(), 1);
        assert_eq!(r.kept[0].plugin_id, "spending-chart");
        assert!(
            r.kept[0].reason.starts_with("edited"),
            "{}",
            r.kept[0].reason
        );
        assert_eq!(
            std::fs::read_to_string(d.0.join("plugins/spending-chart/chart.js")).unwrap(),
            "// mine\n"
        );

        let r = update(&d.0, Mode::Update, &["spending-chart".into()]).unwrap();
        assert_eq!(r.updated, ["spending-chart"]);
        assert_eq!(
            std::fs::read_to_string(r.backups[0].join("chart.js")).unwrap(),
            "// mine\n"
        );
        assert_eq!(
            std::fs::read_to_string(d.0.join("plugins/spending-chart/chart.js")).unwrap(),
            default_file("spending-chart", "chart.js")
        );
        assert!(!d.0.join("plugins/spending-chart/old.js").exists());
        assert!(on_start(&d.0).unwrap().kept.is_empty());

        let err = update(&d.0, Mode::Update, &["nope".into()])
            .unwrap_err()
            .to_string();
        assert!(err.contains("not a default plugin"), "{err}");
    }

    #[test]
    fn an_older_nestegg_keeps_a_newer_default_plugin() {
        let d = Dir::new("downgrade");
        on_start(&d.0).unwrap();
        // A newer Nestegg installed budget 99.0.0 and recorded it.
        let m = d.0.join("plugins/budget/manifest.json");
        let mut manifest: Value =
            serde_json::from_str(&std::fs::read_to_string(&m).unwrap()).unwrap();
        manifest["version"] = "99.0.0".into();
        let text = serde_json::to_string_pretty(&manifest).unwrap();
        std::fs::write(&m, &text).unwrap();
        let mut r = record(&d.0);
        r.plugins
            .get_mut("budget")
            .unwrap()
            .insert("manifest.json".into(), hash(text.as_bytes()));
        save(&d.0, &r);

        let r = on_start(&d.0).unwrap();
        assert!(r.updated.is_empty(), "{r:?}");
        assert_eq!(r.kept.len(), 1);
        assert_eq!(r.kept[0].plugin_id, "budget");
        assert!(
            r.kept[0].reason.starts_with("version 99.0.0 is newer"),
            "{}",
            r.kept[0].reason
        );
        assert_eq!(std::fs::read_to_string(&m).unwrap(), text);
        // --force still replaces it.
        let r = update(&d.0, Mode::Update, &["budget".into()]).unwrap();
        assert_eq!(r.updated, ["budget"]);
    }

    #[test]
    fn removed_plugins_and_pages_stay_removed() {
        let d = Dir::new("removed");
        on_start(&d.0).unwrap();
        std::fs::remove_dir_all(d.0.join("plugins/history-classifier")).unwrap();
        let path = d.0.join("layouts/main.json");
        let mut layout: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        layout["pages"]
            .as_array_mut()
            .unwrap()
            .retain(|p| p["id"] != "spending");
        std::fs::write(&path, layout.to_string()).unwrap();

        let r = on_start(&d.0).unwrap();
        assert!(r.changes().is_empty(), "{r:?}");
        assert!(!d.0.join("plugins/history-classifier").exists());
        assert!(r.kept[0].reason.starts_with("removed"));
        assert!(!page_ids(&d.0).contains(&"spending".to_string()));

        update(&d.0, Mode::Update, &["history-classifier".into()]).unwrap();
        assert!(d.0.join("plugins/history-classifier/main.js").exists());
    }

    #[test]
    fn an_install_from_before_tracking_gets_new_plugins_and_pages_but_keeps_its_own() {
        let d = Dir::new("legacy");
        on_start(&d.0).unwrap();
        // Before tracking: no record, no budget or chart yet, an older register.
        std::fs::remove_file(d.0.join(RECORD)).unwrap();
        std::fs::remove_dir_all(d.0.join("plugins/budget")).unwrap();
        std::fs::remove_dir_all(d.0.join("plugins/spending-chart")).unwrap();
        std::fs::write(d.0.join("plugins/register/register.js"), "// old\n").unwrap();
        let path = d.0.join("layouts/main.json");
        let mut layout: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        layout["pages"].as_array_mut().unwrap().truncate(2);
        layout["title"] = "Our money".into();
        std::fs::write(&path, layout.to_string()).unwrap();

        let r = on_start(&d.0).unwrap();
        assert_eq!(r.installed, ["budget", "spending-chart"]);
        assert_eq!(
            r.pages_added,
            [
                "journal",
                "budget",
                "spending",
                "investments",
                "goals",
                "rates"
            ]
        );
        assert_eq!(
            page_ids(&d.0),
            [
                "accounts",
                "review",
                "journal",
                "budget",
                "spending",
                "investments",
                "goals",
                "rates"
            ]
        );
        let layout: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(layout["title"], "Our money");
        assert_eq!(r.kept.len(), 1);
        assert!(
            r.kept[0].reason.starts_with("differs"),
            "{}",
            r.kept[0].reason
        );
        assert_eq!(
            std::fs::read_to_string(d.0.join("plugins/register/register.js")).unwrap(),
            "// old\n"
        );
    }

    #[test]
    fn with_auto_update_off_only_missing_plugins_are_installed() {
        let d = Dir::new("off");
        on_start(&d.0).unwrap();
        install_old_version(&d.0, "budget", "main.js");
        std::fs::write(
            d.0.join(crate::settings::FILE),
            r#"{"auto_update_defaults": false}"#,
        )
        .unwrap();
        assert!(!crate::settings::auto_update(&d.0).unwrap());
        let r = on_start(&d.0).unwrap();
        assert!(r.changes().is_empty() && r.kept.is_empty(), "{r:?}");
        assert_eq!(
            std::fs::read_to_string(d.0.join("plugins/budget/main.js")).unwrap(),
            "// old version\n"
        );
        // `nestegg update` still updates on request.
        assert_eq!(update(&d.0, Mode::Update, &[]).unwrap().updated, ["budget"]);

        std::fs::write(
            d.0.join(crate::settings::FILE),
            r#"{"auto_update_defaults": "yes"}"#,
        )
        .unwrap();
        assert!(
            crate::settings::auto_update(&d.0)
                .unwrap_err()
                .to_string()
                .contains("must be true or false")
        );
    }

    #[test]
    fn an_install_from_when_plugins_were_mods_is_renamed() {
        let d = Dir::new("mods");
        on_start(&d.0).unwrap();
        // Make it look like an install from before the rename.
        std::fs::rename(d.0.join("plugins"), d.0.join("mods")).unwrap();
        let layout = d.0.join("layouts/main.json");
        let old = std::fs::read_to_string(&layout)
            .unwrap()
            .replace("\"plugin\":", "\"mod\":");
        std::fs::write(&layout, old).unwrap();
        let mut r = record(&d.0);
        let ids: Vec<String> = r.plugins.keys().cloned().collect();
        let text = serde_json::to_string(&r)
            .unwrap()
            .replace("\"plugins\":", "\"mods\":");
        std::fs::write(d.0.join(RECORD), text).unwrap();

        let report = on_start(&d.0).unwrap();
        assert!(!d.0.join("mods").exists());
        assert!(d.0.join("plugins/budget/manifest.json").is_file());
        assert!(
            report.installed.is_empty() && report.updated.is_empty(),
            "{report:?}"
        );
        let text = std::fs::read_to_string(&layout).unwrap();
        assert!(
            text.contains("\"plugin\": \"budget\"") && !text.contains("\"mod\""),
            "{text}"
        );
        r = record(&d.0);
        assert_eq!(r.plugins.keys().cloned().collect::<Vec<_>>(), ids);
    }
}
