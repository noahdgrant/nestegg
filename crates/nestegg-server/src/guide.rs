//! The agent guide: a fixed template filled in from this install (paths,
//! actions, views, plugins). `nestegg guide` prints it and the app writes it to
//! AGENTS.md in the config folder.

use std::fmt::Write as _;
use std::path::Path;

use nestegg_core::Action;
use nestegg_plugins::Host;

const TEMPLATE: &str = include_str!("../guide.md");
const CHAT_TEMPLATE: &str = include_str!("../chat-guide.md");

pub struct GuidePaths<'a> {
    pub book: &'a Path,
    pub config_dir: &'a Path,
    pub port: u16,
}

pub fn guide(host: &Host, paths: &GuidePaths) -> String {
    TEMPLATE
        .replace("{{paths}}", &paths_section(paths))
        .replace("{{actions}}", &actions_section())
        .replace("{{views}}", &views_section(host))
        .replace("{{plugins}}", &plugins_section(host, paths.config_dir))
}

/// The guide for chat apps (Claude, ChatGPT) that reach Nestegg through its
/// MCP server: tools instead of commands, and nothing about writing plugins,
/// which needs file access those apps don't have.
pub fn chat_guide(host: &Host, paths: &GuidePaths) -> String {
    let chat_paths = format!(
        "- Book: `{}`\n- Backups: `{}`\n- The app: http://127.0.0.1:{}/ while it runs",
        paths.book.display(),
        nestegg_core::backup::dir_for(paths.book).display(),
        paths.port
    );
    CHAT_TEMPLATE
        .replace("{{paths}}", &chat_paths)
        .replace("{{actions}}", &chat_actions_section())
        .replace("{{commands}}", &commands_section(host))
        .replace("{{views}}", &views_section(host))
}

fn chat_actions_section() -> String {
    let mut s = String::new();
    for (name, about, example) in Action::EXAMPLES {
        let _ = writeln!(
            s,
            "- `{name}`: {about}\n  `{{\"name\": \"{name}\", \"args\": {example}}}`"
        );
    }
    s.trim_end().to_string()
}

fn commands_section(host: &Host) -> String {
    let mut s = String::new();
    for m in host.plugins() {
        let mf = &m.manifest;
        let commands = host.commands(&mf.id);
        if commands.is_empty() {
            continue;
        }
        let _ = writeln!(s, "- `{}` ({}):", mf.id, mf.name);
        for c in &commands {
            let about = mf
                .commands
                .get(c)
                .map(String::as_str)
                .unwrap_or("undocumented");
            let _ = writeln!(s, "  - `{c}`: {about}");
        }
    }
    if s.is_empty() {
        s.push_str("None installed.");
    }
    s.trim_end().to_string()
}

fn paths_section(p: &GuidePaths) -> String {
    format!(
        "- Book: `{}` (`--book` or `NESTEGG_BOOK` for one command; `nestegg location <folder>` moves it for good)\n\
         - Backups: `{}`\n\
         - Config folder: `{}` (`--config` or `NESTEGG_CONFIG`), holding `plugins/` and `layouts/`\n\
         - App: http://127.0.0.1:{}/ while `nestegg serve` runs",
        p.book.display(),
        nestegg_core::backup::dir_for(p.book).display(),
        p.config_dir.display(),
        p.port
    )
}

fn actions_section() -> String {
    let mut s = String::new();
    for (name, about, example) in Action::EXAMPLES {
        let _ = writeln!(
            s,
            "- `{name}`: {about}\n  `nestegg action {name} '{example}'`"
        );
    }
    s.trim_end().to_string()
}

fn views_section(host: &Host) -> String {
    let book = host.book();
    let names = book
        .query("SELECT name FROM sqlite_master WHERE type = 'view' ORDER BY name")
        .map(|r| r.rows)
        .unwrap_or_default();
    let mut s = String::from("| View | Columns |\n| --- | --- |\n");
    for row in names {
        let Some(name) = row.get("name").and_then(|v| v.as_str()) else {
            continue;
        };
        let columns = book.columns_of(name).unwrap_or_default().join(", ");
        let _ = writeln!(s, "| `{name}` | {columns} |");
    }
    s.trim_end().to_string()
}

fn plugins_section(host: &Host, config_dir: &Path) -> String {
    let mut s = String::new();
    for m in host.plugins() {
        let mf = &m.manifest;
        let _ = writeln!(s, "### {} (`{}`)\n", mf.name, mf.id);
        if !mf.description.is_empty() {
            let _ = writeln!(s, "{}\n", mf.description);
        }
        let folder = m.dir.strip_prefix(config_dir).unwrap_or(&m.dir);
        let _ = writeln!(s, "- Folder: `{}/`", folder.display());
        let list = |v: &[String]| {
            v.iter()
                .map(|x| format!("`{x}`"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        if let Some(ui) = &mf.ui {
            let _ = writeln!(s, "- Page: `{ui}`");
        }
        let commands = host.commands(&mf.id);
        if !commands.is_empty() {
            let _ = writeln!(
                s,
                "- Commands, run with `nestegg run {} <command> '<json>'`:",
                mf.id
            );
            for c in &commands {
                match mf.commands.get(c) {
                    Some(about) => {
                        let _ = writeln!(s, "  - `{c}`: {about}");
                    }
                    None => {
                        let _ = writeln!(s, "  - `{c}`: undocumented; read the plugin's `main.js`");
                    }
                }
            }
        }
        if !mf.permissions.actions.is_empty() {
            let _ = writeln!(s, "- May call: {}", list(&mf.permissions.actions));
        }
        if !mf.events.is_empty() {
            let _ = writeln!(s, "- Reacts to: {}", list(&mf.events));
        }
        let views: Vec<String> = mf.views.keys().map(|v| mf.view_name(v)).collect();
        if !views.is_empty() {
            let _ = writeln!(s, "- Publishes: {}", list(&views));
        }
        for (iface, view) in &mf.provides {
            let _ = writeln!(s, "- Provides `{iface}` (from `{}`)", mf.view_name(view));
        }
        for iface in mf.uses.keys() {
            let _ = writeln!(s, "- Uses `i_{iface}`");
        }
        s.push('\n');
    }
    if !host.problems.is_empty() {
        s.push_str("### Plugins that failed to load\n\n");
        for p in &host.problems {
            let _ = writeln!(s, "- `{}`: {}", p.plugin_id, p.message);
        }
    }
    s.trim_end().to_string()
}

const AGENTS_HEADER: &str = "<!-- Written by Nestegg each time it starts and after plugins change. \
Edits here are replaced; run `nestegg guide` for the current text. -->\n\n";

/// Write AGENTS.md (and a CLAUDE.md that includes it) into the config folder
/// so agents started there find the guide. Files are only written when their
/// contents change.
pub fn write_agent_files(config_dir: &Path, guide: &str) -> std::io::Result<()> {
    write_if_changed(
        &config_dir.join("AGENTS.md"),
        &format!("{AGENTS_HEADER}{guide}"),
    )?;
    let claude = config_dir.join("CLAUDE.md");
    if !claude.exists() {
        std::fs::write(claude, "@AGENTS.md\n")?;
    }
    Ok(())
}

fn write_if_changed(path: &Path, text: &str) -> std::io::Result<()> {
    if std::fs::read_to_string(path).is_ok_and(|old| old == text) {
        return Ok(());
    }
    std::fs::write(path, text)
}

/// File names the config watcher ignores because Nestegg writes them itself.
pub(crate) const GENERATED: &[&str] = &["AGENTS.md", "CLAUDE.md"];
