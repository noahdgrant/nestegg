mod mcp;

use std::io::Read;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use nestegg_core::{Action, Book, Ctx, UndoTarget, backup, export};
use nestegg_plugins::Host;
use serde_json::{Value, json};

/// Nestegg: household finances from a small core you customize with plugins.
///
/// Output is JSON so people, scripts and agents can all use it.
#[derive(Parser)]
#[command(version)]
struct Cli {
    /// Book file. Defaults to settings.json's "book" (see `nestegg location`),
    /// or ~/.local/share/nestegg/book.sqlite.
    #[arg(long, global = true, env = "NESTEGG_BOOK")]
    book: Option<PathBuf>,

    /// Config folder holding plugins/. Defaults to ~/.config/nestegg.
    #[arg(long, global = true, env = "NESTEGG_CONFIG")]
    config: Option<PathBuf>,

    /// Who is making changes: user, agent or plugin:<id>.
    #[arg(long, global = true, default_value = "user", env = "NESTEGG_ACTOR")]
    actor: String,

    /// Group id; changes in a group undo together. Each command gets a new
    /// group when this is not set.
    #[arg(long, global = true, env = "NESTEGG_GROUP")]
    group: Option<String>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum PluginsCmd {
    /// Turn a plugin on.
    On { id: String },
    /// Turn a plugin off. Its files and data are kept.
    Off { id: String },
}

#[derive(Subcommand)]
enum Command {
    /// Apply an action, e.g.
    /// `nestegg action account.create '{"name":"Chequing","kind":"asset"}'`.
    /// Pass `-` as ARGS to read JSON from stdin.
    Action {
        /// Action name; see `nestegg actions`.
        name: String,
        /// Action arguments as a JSON object.
        #[arg(default_value = "{}")]
        args: String,
        /// Show the result, and what plugins would do in reaction, without saving.
        #[arg(long)]
        dry_run: bool,
    },
    /// List the available action names.
    Actions,
    /// Import a bank file into an account using a parser plugin.
    Import {
        file: PathBuf,
        /// Account id to import into.
        #[arg(long)]
        account: i64,
        #[arg(long, default_value = "generic-csv")]
        parser: String,
        /// Column mapping as JSON; saved per account by the generic CSV
        /// parser, so it's only needed the first time.
        #[arg(long)]
        mapping: Option<String>,
        /// Show what would be imported without saving it.
        #[arg(long)]
        dry_run: bool,
    },
    /// Run a plugin command, e.g. `nestegg run import-review list`.
    Run {
        plugin_id: String,
        command: String,
        /// Arguments as a JSON object.
        #[arg(default_value = "{}")]
        args: String,
        /// Show the result, and what plugins would do in reaction, without saving.
        #[arg(long)]
        dry_run: bool,
    },
    /// List installed plugins (on, off, or failed to load), or turn one on
    /// or off. A plugin that's off doesn't run, react to events or show a page.
    Plugins {
        #[command(subcommand)]
        action: Option<PluginsCmd>,
    },
    /// Start the app in your browser at http://127.0.0.1:PORT/.
    Serve {
        #[arg(long, default_value_t = 7420, env = "NESTEGG_PORT")]
        port: u16,
    },
    /// Check every plugin loads; exits non-zero if any fails.
    Check,
    /// Run a read-only SQL query over the v_* views.
    Query { sql: String },
    /// Account balances (shortcut for a query on v_balances).
    Balances,
    /// Undo the last change (with its group), a specific change, or a group.
    Undo {
        #[arg(long, conflicts_with = "undo_group")]
        change: Option<i64>,
        #[arg(long = "undo-group", value_name = "GROUP")]
        undo_group: Option<String>,
    },
    /// Render a page of the app to PNG files in a headless browser (Chrome,
    /// Chromium or Edge) and list errors its scripts hit. The app need not be
    /// running.
    Screenshot {
        /// Page id from the layout; defaults to the first page.
        page: Option<String>,
        #[arg(long, value_enum, default_value_t = ThemeArg::Both)]
        theme: ThemeArg,
        #[arg(long, default_value_t = 1280)]
        width: u32,
        #[arg(long, default_value_t = 800)]
        height: u32,
        /// Milliseconds to let the page load and draw.
        #[arg(long, default_value_t = 1500)]
        wait: u64,
        /// Folder for the PNG files. Defaults to a nestegg-screenshots folder
        /// in the system temp folder.
        #[arg(long)]
        out: Option<PathBuf>,
        /// Set shared page state first, e.g. --state account_id=2 (value is
        /// JSON, or a string). Repeatable.
        #[arg(long, value_name = "KEY=VALUE")]
        state: Vec<String>,
        /// Click an element by its visible text before capturing. Repeatable;
        /// runs in order after --state.
        #[arg(long, value_name = "TEXT")]
        click: Vec<String>,
        /// Steps as a JSON array (or @file): click, fill, state, wait, shot.
        /// See `nestegg guide`.
        #[arg(long, conflicts_with_all = ["state", "click"])]
        steps: Option<String>,
    },
    /// Import a GnuCash book (XML, as GnuCash saves it) into this book, which
    /// must be new. Accounts, transactions and cleared status come across;
    /// every balance is checked against GnuCash and nothing is saved if one
    /// differs. The import is one group, so one undo removes it.
    ImportGnucash {
        file: PathBuf,
        /// Check everything and show the result without saving.
        #[arg(long)]
        dry_run: bool,
    },
    /// Install default plugins that are new in this version, update the ones
    /// nobody edited, and add new default pages to the layout. Edited default
    /// plugins are kept and listed. This also runs whenever Nestegg starts,
    /// unless settings.json has "auto_update_defaults": false.
    Update {
        /// Replace this edited or removed default plugin with this version's,
        /// backing up the old folder. Repeat for several.
        #[arg(long, value_name = "PLUGIN")]
        force: Vec<String>,
    },
    /// Print the guide for agents: paths, actions, views, installed plugins, how
    /// to write plugins and layouts. Also refreshes AGENTS.md in the config folder,
    /// except in the usual folder when --book or NESTEGG_BOOK names the book.
    Guide,
    /// The agent skill that teaches Claude, Codex and similar agents to use
    /// Nestegg from any folder.
    Skill {
        #[command(subcommand)]
        command: SkillCommand,
    },
    /// Back up the book now. Without a path the copy goes in the backups
    /// folder next to the book, where the newest `backups_kept` (settings.json,
    /// default 10) are kept. Nestegg also backs up by itself each time the app
    /// starts, once a day when commands run, and before upgrading a book.
    Backup {
        /// Write the copy here instead; it must not exist yet.
        path: Option<PathBuf>,
    },
    /// List the kept backups, oldest first.
    Backups,
    /// Show where the book is kept, or keep it in FOLDER from now on. FOLDER
    /// without a book in it: the book and its backups move there. FOLDER with a
    /// book already in it: Nestegg uses that book, and leaves the current one
    /// where it is. Saved in settings.json as "book"; a running app follows.
    Location {
        /// A full path, such as ~/Documents/Nestegg.
        folder: Option<String>,
        /// Only say what would happen.
        #[arg(long)]
        dry_run: bool,
    },
    /// Replace the book with a backup. The backup is checked first, and the
    /// current book is backed up before it is replaced, so a restore can be
    /// undone by restoring that copy. Quit the app first.
    Restore { file: PathBuf },
    /// Write the whole book out, so it's never locked in: `csv` has one row
    /// per posting; `ledger` is a journal hledger and ledger-cli read, with
    /// account types, exchange rates and other currencies.
    Export {
        #[arg(long, value_enum)]
        format: ExportFormat,
        /// Write to this file instead of stdout.
        #[arg(long, short)]
        output: Option<PathBuf>,
    },
    /// Serve Nestegg to chat apps (the Claude or ChatGPT desktop app) over the
    /// Model Context Protocol on stdin and stdout. Changes are made as `agent`.
    Mcp,
    /// Show recent changes, newest first.
    Log {
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum ExportFormat {
    Csv,
    Ledger,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum ThemeArg {
    Light,
    Dark,
    Both,
}

#[derive(Subcommand)]
enum SkillCommand {
    /// Install the skill for your agents: ~/.claude/skills/nestegg (Claude)
    /// and ~/.agents/skills/nestegg (Codex and others).
    Install {
        /// Install into these skills folders instead, e.g. ~/.codex/skills.
        #[arg(long = "dir", value_name = "SKILLS_DIR")]
        dirs: Vec<PathBuf>,
    },
    /// Print the skill.
    Show,
}

const SKILL: &str = include_str!("../skills/nestegg/SKILL.md");

/// Default skills folders: Claude's, and the shared one Codex reads.
fn default_skill_dirs() -> Result<Vec<PathBuf>> {
    let home = home()?;
    Ok(vec![
        home.join(".claude/skills"),
        home.join(".agents/skills"),
    ])
}

fn skill_installed() -> bool {
    default_skill_dirs()
        .map(|dirs| dirs.iter().any(|d| d.join("nestegg/SKILL.md").is_file()))
        .unwrap_or(true)
}

fn home() -> Result<PathBuf> {
    nestegg_server::paths::home()
}

impl Cli {
    fn book_path(&self) -> Result<PathBuf> {
        Ok(match &self.book {
            Some(p) => p.clone(),
            None => nestegg_server::location::book_path(&self.config_dir()?)?,
        })
    }

    fn config_dir(&self) -> Result<PathBuf> {
        Ok(match &self.config {
            Some(p) => p.clone(),
            None => nestegg_server::paths::default_config_dir()?,
        })
    }

    fn plugins_dir(&self) -> Result<PathBuf> {
        Ok(self.config_dir()?.join("plugins"))
    }

    fn ctx(&self, dry_run: bool) -> Ctx {
        Ctx {
            actor: self.actor.clone(),
            group_id: self.group.clone(),
            dry_run,
        }
    }

    fn open_book(&self) -> Result<Book> {
        let path = self.book_path()?;
        nestegg_server::backups::open_book(
            &path,
            &self.config_dir()?,
            nestegg_server::backups::When::Daily,
        )
    }

    /// Open the book with plugins loaded, installing or updating default plugins
    /// first (see `nestegg update`).
    fn open_host(&self) -> Result<Host> {
        let plugins = self.plugins_dir()?;
        for line in nestegg_server::defaults::on_start(&self.config_dir()?)?.changes() {
            eprintln!("{line}");
        }
        let off = nestegg_server::settings::disabled_plugins(&self.config_dir()?)?;
        let host = Host::load(self.open_book()?, &plugins, &off)?;
        for p in &host.problems {
            eprintln!(
                "warning: plugin '{}' did not load: {}",
                p.plugin_id, p.message
            );
        }
        Ok(host)
    }
}

fn print(v: &impl serde::Serialize) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(v)?);
    Ok(())
}

fn json_object(raw: &str, what: &str) -> Result<Value> {
    let raw = if raw == "-" {
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s)?;
        s
    } else {
        raw.to_string()
    };
    let v: Value = serde_json::from_str(&raw).with_context(|| format!("{what} must be JSON"))?;
    if !v.is_object() {
        bail!("{what} must be a JSON object");
    }
    Ok(v)
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match &cli.command {
        Command::Actions => print(&Action::NAMES),
        Command::Action {
            name,
            args,
            dry_run,
        } => {
            let mut obj = json_object(args, "ARGS")?;
            obj.as_object_mut()
                .expect("checked object")
                .insert("action".into(), json!(name));
            let action: Action = serde_json::from_value(obj)
                .with_context(|| format!("invalid arguments for '{name}'"))?;
            print(&cli.open_host()?.apply(cli.ctx(*dry_run), action)?)
        }
        Command::Import {
            file,
            account,
            parser,
            mapping,
            dry_run,
        } => {
            let text = std::fs::read_to_string(file)
                .with_context(|| format!("reading {}", file.display()))?;
            let mut options = json!({});
            if let Some(m) = mapping {
                options["mapping"] = json_object(m, "--mapping")?;
            }
            let name = file
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let mut host = cli.open_host()?;
            print(&host.import_file(cli.ctx(*dry_run), *account, parser, &name, &text, options)?)
        }
        Command::Run {
            plugin_id,
            command,
            args,
            dry_run,
        } => {
            let args = json_object(args, "ARGS")?;
            print(
                &cli.open_host()?
                    .command(cli.ctx(*dry_run), plugin_id, command, args)?,
            )
        }
        Command::Plugins { action } => {
            let config = cli.config_dir()?;
            if let Some(PluginsCmd::On { id } | PluginsCmd::Off { id }) = &action {
                let on = matches!(action, Some(PluginsCmd::On { .. }));
                if !cli.plugins_dir()?.join(id).join("manifest.json").is_file() {
                    bail!("no plugin '{id}' in {}", cli.plugins_dir()?.display());
                }
                let changed = nestegg_server::settings::set_plugin_enabled(&config, id, on)?;
                return print(&json!({ "id": id, "on": on, "changed": changed }));
            }
            let host = cli.open_host()?;
            print(&json!({ "plugins": nestegg_server::plugins::list(&host, &cli.plugins_dir()?) }))
        }
        Command::Check => {
            let host = cli.open_host()?;
            let book = cli.book_path()?;
            let mut ok = Vec::new();
            let mut pages = serde_json::Map::new();
            for m in host.plugins() {
                let id = m.manifest.id.clone();
                let mut problems = nestegg_plugins::check_page_scripts(m);
                problems.extend(
                    nestegg_server::page_errors::current(&book, &id, &m.dir)
                        .into_iter()
                        .rev()
                        .take(5)
                        .map(|e| format!("in the app: {}", e.message)),
                );
                if problems.is_empty() {
                    ok.push(id);
                } else {
                    pages.insert(id, json!(problems));
                }
            }
            let layout = nestegg_server::check_layout(&cli.config_dir()?).err();
            print(&json!({
                "ok": ok,
                "failed": host.problems,
                "page_errors": pages,
                "layout_error": layout,
            }))?;
            if !host.problems.is_empty() || !pages.is_empty() || layout.is_some() {
                std::process::exit(1);
            }
            Ok(())
        }
        Command::Screenshot {
            page,
            theme,
            width,
            height,
            wait,
            out,
            state,
            click,
            steps,
        } => {
            use nestegg_server::screenshot::{Options, Theme, parse_steps, screenshot};
            let steps = match steps {
                Some(raw) => {
                    let text = match raw.strip_prefix('@') {
                        Some(path) => std::fs::read_to_string(path)
                            .with_context(|| format!("reading {path}"))?,
                        None => raw.clone(),
                    };
                    let v: Value = serde_json::from_str(&text).context("--steps must be JSON")?;
                    parse_steps(&v)?
                }
                None => {
                    let mut v = Vec::new();
                    for kv in state {
                        let (k, val) = kv.split_once('=').context("--state takes KEY=VALUE")?;
                        let val = serde_json::from_str(val).unwrap_or_else(|_| json!(val));
                        v.push(json!({ "state": { k: val } }));
                    }
                    for text in click {
                        v.push(json!({ "click": text }));
                    }
                    parse_steps(&json!(v))?
                }
            };
            let themes = match theme {
                ThemeArg::Light => vec![Theme::Light],
                ThemeArg::Dark => vec![Theme::Dark],
                ThemeArg::Both => vec![Theme::Light, Theme::Dark],
            };
            // Plugins and the layout must exist before the page can render.
            drop(cli.open_host()?);
            let cfg = nestegg_server::Config {
                book: cli.book_path()?,
                config_dir: cli.config_dir()?,
                port: 0,
                book_named: cli.book.is_some(),
            };
            let opts = Options {
                page: page.clone(),
                themes,
                width: *width,
                height: *height,
                wait: std::time::Duration::from_millis(*wait),
                out_dir: out
                    .clone()
                    .unwrap_or_else(|| std::env::temp_dir().join("nestegg-screenshots")),
                steps,
            };
            let shot = tokio::runtime::Runtime::new()?.block_on(screenshot(cfg, opts))?;
            print(&shot)
        }
        Command::ImportGnucash { file, dry_run } => {
            let bytes =
                std::fs::read(file).with_context(|| format!("reading {}", file.display()))?;
            let gnucash = nestegg_gnucash::read_file(&bytes)?;
            let mut ctx = cli.ctx(false);
            if ctx.group_id.is_none() {
                let secs = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                ctx.group_id = Some(format!("gnucash-import-{secs}"));
            }
            let mut book = cli.open_book()?;
            print(&nestegg_gnucash::import(
                &mut book, &gnucash, &ctx, *dry_run,
            )?)
        }
        Command::Update { force } => {
            let report = nestegg_server::defaults::update(
                &cli.config_dir()?,
                nestegg_server::defaults::Mode::Update,
                force,
            )?;
            print(&report)
        }
        Command::Guide => {
            let host = cli.open_host()?;
            let (book, config_dir) = (cli.book_path()?, cli.config_dir()?);
            let port = std::env::var("NESTEGG_PORT")
                .ok()
                .and_then(|p| p.parse().ok())
                .unwrap_or(7420);
            let text = nestegg_server::guide(
                &host,
                &nestegg_server::GuidePaths {
                    book: &book,
                    config_dir: &config_dir,
                    port,
                },
            );
            if nestegg_server::paths::keeps_guide(&config_dir, cli.book.is_some()) {
                nestegg_server::write_agent_files(&config_dir, &text)
                    .with_context(|| format!("writing AGENTS.md in {}", config_dir.display()))?;
            }
            print!("{text}");
            Ok(())
        }
        Command::Skill {
            command: SkillCommand::Show,
        } => {
            print!("{SKILL}");
            Ok(())
        }
        Command::Skill {
            command: SkillCommand::Install { dirs },
        } => {
            let dirs = if dirs.is_empty() {
                default_skill_dirs()?
            } else {
                dirs.clone()
            };
            let mut installed = Vec::new();
            for dir in dirs {
                let dir = dir.join("nestegg");
                std::fs::create_dir_all(&dir)
                    .with_context(|| format!("creating {}", dir.display()))?;
                let file = dir.join("SKILL.md");
                std::fs::write(&file, SKILL)
                    .with_context(|| format!("writing {}", file.display()))?;
                installed.push(file);
            }
            print(&json!({ "installed": installed }))
        }
        Command::Serve { port } => {
            if !skill_installed() {
                eprintln!(
                    "tip: run `nestegg skill install` so Claude or Codex can change Nestegg for you"
                );
            }
            let cfg = nestegg_server::Config {
                book: cli.book_path()?,
                config_dir: cli.config_dir()?,
                port: *port,
                book_named: cli.book.is_some(),
            };
            tokio::runtime::Runtime::new()?.block_on(nestegg_server::serve(cfg))
        }
        Command::Query { sql } => print(&cli.open_book()?.query(sql)?.rows),
        Command::Balances => print(
            &cli.open_book()?
                .query("SELECT * FROM v_balances WHERE archived = 0 ORDER BY kind, account_name")?
                .rows,
        ),
        Command::Undo { change, undo_group } => {
            let target = match (change, undo_group) {
                (Some(id), _) => UndoTarget::Change(*id),
                (_, Some(g)) => UndoTarget::Group(g.clone()),
                _ => UndoTarget::Last,
            };
            let undone = cli.open_book()?.undo(&cli.ctx(false), target)?;
            print(&json!({ "undone": undone }))
        }
        Command::Mcp => {
            let stdin = std::io::stdin();
            mcp::serve(&cli, stdin.lock(), std::io::stdout())
        }
        Command::Log { limit } => print(&cli.open_book()?.changes(*limit)?),
        Command::Backup { path } => {
            // Not open_book: its automatic backup would make a second copy.
            let book_path = cli.book_path()?;
            let (book, _) = backup::open_upgrading(&book_path, &backup::dir_for(&book_path))?;
            let written = match path {
                Some(p) => {
                    backup::write_to(&book, p)?;
                    p.clone()
                }
                None => {
                    let dir = backup::dir_for(&cli.book_path()?);
                    let p = backup::take(&book, &dir, None)?;
                    let keep = nestegg_server::settings::backups_kept(&cli.config_dir()?)?;
                    backup::prune(&dir, keep.max(1))?;
                    p
                }
            };
            print(&json!({ "backup": written }))
        }
        Command::Backups => print(&backup::list(&backup::dir_for(&cli.book_path()?))?),
        Command::Location { folder, dry_run } => {
            use nestegg_server::location;
            let current = cli.book_path()?;
            let Some(folder) = folder else {
                return print(&location::describe(&current)?);
            };
            if cli.book.is_some() {
                anyhow::bail!(
                    "--book or NESTEGG_BOOK picks the book for this command only; leave it out to move the book"
                );
            }
            let plan = location::plan(&current, folder)?;
            if *dry_run {
                return print(&json!({ "plan": plan }));
            }
            let mut book = cli.open_book()?;
            let out = location::carry_out(&plan, &mut book, &cli.config_dir()?)?;
            print(&json!({ "plan": plan, "outcome": out }))
        }
        Command::Restore { file } => {
            let book = cli.book_path()?;
            let safety = backup::restore(&book, file, &backup::dir_for(&book))
                .with_context(|| format!("restoring {}", file.display()))?;
            print(&json!({ "restored": file, "previous_book_saved_to": safety }))
        }
        Command::Export { format, output } => {
            let book = cli.open_book()?;
            let mut buf = Vec::new();
            match format {
                ExportFormat::Csv => export::csv(&book, &mut buf)?,
                ExportFormat::Ledger => export::ledger(&book, &mut buf)?,
            }
            match output {
                Some(path) => std::fs::write(path, &buf)
                    .with_context(|| format!("writing {}", path.display()))?,
                None => std::io::Write::write_all(&mut std::io::stdout(), &buf)?,
            }
            Ok(())
        }
    }
}
