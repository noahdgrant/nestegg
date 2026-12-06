use std::io::Read;
use std::path::PathBuf;

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use nestegg_core::{Action, Book, Ctx, UndoTarget};
use nestegg_mods::{install_defaults, Host};
use serde_json::{json, Value};

/// Nestegg: household finances from a small core you customize with mods.
///
/// Output is JSON so people, scripts and agents can all use it.
#[derive(Parser)]
#[command(version)]
struct Cli {
    /// Book file. Defaults to ~/.local/share/nestegg/book.sqlite.
    #[arg(long, global = true, env = "NESTEGG_BOOK")]
    book: Option<PathBuf>,

    /// Config folder holding mods/. Defaults to ~/.config/nestegg.
    #[arg(long, global = true, env = "NESTEGG_CONFIG")]
    config: Option<PathBuf>,

    /// Who is making changes: user, agent or mod:<id>.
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
        /// Show the result without saving it.
        #[arg(long)]
        dry_run: bool,
    },
    /// List the available action names.
    Actions,
    /// Import a bank file into an account using a parser mod.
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
    /// Run a mod command, e.g. `nestegg run import-review list`.
    Run {
        mod_id: String,
        command: String,
        /// Arguments as a JSON object.
        #[arg(default_value = "{}")]
        args: String,
    },
    /// List installed mods and any that failed to load.
    Mods,
    /// Start the app in your browser at http://127.0.0.1:PORT/.
    Serve {
        #[arg(long, default_value_t = 7420, env = "NESTEGG_PORT")]
        port: u16,
    },
    /// Check every mod loads; exits non-zero if any fails.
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
    /// Show recent changes, newest first.
    Log {
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
}

fn home() -> Result<PathBuf> {
    Ok(PathBuf::from(
        std::env::var_os("HOME").context("HOME is not set; pass --book and --config")?,
    ))
}

impl Cli {
    fn book_path(&self) -> Result<PathBuf> {
        Ok(match &self.book {
            Some(p) => p.clone(),
            None => home()?.join(".local/share/nestegg/book.sqlite"),
        })
    }

    fn config_dir(&self) -> Result<PathBuf> {
        Ok(match &self.config {
            Some(p) => p.clone(),
            None => home()?.join(".config/nestegg"),
        })
    }

    fn mods_dir(&self) -> Result<PathBuf> {
        Ok(self.config_dir()?.join("mods"))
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
        if let Some(dir) = path.parent()
            && !dir.as_os_str().is_empty()
        {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        Book::open(&path).with_context(|| format!("opening book {}", path.display()))
    }

    /// Open the book with mods loaded, installing default mods that are missing.
    fn open_host(&self) -> Result<Host> {
        let mods = self.mods_dir()?;
        std::fs::create_dir_all(&mods).with_context(|| format!("creating {}", mods.display()))?;
        for dir in install_defaults(&mods)? {
            eprintln!("installed default mod {}", dir.display());
        }
        let host = Host::load(self.open_book()?, &mods)?;
        for p in &host.problems {
            eprintln!("warning: mod '{}' did not load: {}", p.mod_id, p.message);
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
            mod_id,
            command,
            args,
        } => {
            let args = json_object(args, "ARGS")?;
            print(&cli.open_host()?.command(cli.ctx(false), mod_id, command, args)?)
        }
        Command::Mods => {
            let host = cli.open_host()?;
            let mods: Vec<Value> = host
                .mods()
                .map(|m| {
                    json!({
                        "id": m.manifest.id,
                        "name": m.manifest.name,
                        "version": m.manifest.version,
                        "kinds": m.manifest.kinds,
                        "events": m.manifest.events,
                        "actions": m.manifest.permissions.actions,
                        "views": m.manifest.views.keys().map(|v| m.manifest.view_name(v)).collect::<Vec<_>>(),
                        "dir": m.dir,
                    })
                })
                .collect();
            print(&json!({ "mods": mods, "failed": host.problems }))
        }
        Command::Check => {
            let host = cli.open_host()?;
            let ok: Vec<&str> = host.mods().map(|m| m.manifest.id.as_str()).collect();
            let layout = nestegg_server::check_layout(&cli.config_dir()?).err();
            print(&json!({ "ok": ok, "failed": host.problems, "layout_error": layout }))?;
            if !host.problems.is_empty() || layout.is_some() {
                std::process::exit(1);
            }
            Ok(())
        }
        Command::Serve { port } => {
            let cfg = nestegg_server::Config {
                book: cli.book_path()?,
                config_dir: cli.config_dir()?,
                port: *port,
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
        Command::Log { limit } => print(&cli.open_book()?.changes(*limit)?),
    }
}
