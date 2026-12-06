use std::io::Read;
use std::path::PathBuf;

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use nestegg_core::{Action, Book, Ctx, UndoTarget};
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

    /// Who is making changes: user, agent or mod:<id>.
    #[arg(long, global = true, default_value = "user", env = "NESTEGG_ACTOR")]
    actor: String,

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
        /// Group id; changes in a group undo together.
        #[arg(long, env = "NESTEGG_GROUP")]
        group: Option<String>,
    },
    /// List the available action names.
    Actions,
    /// Run a read-only SQL query over the v_* views.
    Query { sql: String },
    /// Account balances (shortcut for a query on v_balances).
    Balances,
    /// Undo the last change (with its group), a specific change, or a group.
    Undo {
        #[arg(long, conflicts_with = "group")]
        change: Option<i64>,
        #[arg(long)]
        group: Option<String>,
    },
    /// Show recent changes, newest first.
    Log {
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
}

fn default_book() -> Result<PathBuf> {
    let home = std::env::var_os("HOME").context("HOME is not set; pass --book")?;
    Ok(PathBuf::from(home).join(".local/share/nestegg/book.sqlite"))
}

fn open(cli: &Cli) -> Result<Book> {
    let path = match &cli.book {
        Some(p) => p.clone(),
        None => default_book()?,
    };
    if let Some(dir) = path.parent()
        && !dir.as_os_str().is_empty()
    {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    Book::open(&path).with_context(|| format!("opening book {}", path.display()))
}

fn print(v: &impl serde::Serialize) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(v)?);
    Ok(())
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match &cli.command {
        Command::Actions => print(&Action::NAMES),
        Command::Action {
            name,
            args,
            dry_run,
            group,
        } => {
            let raw = if args == "-" {
                let mut s = String::new();
                std::io::stdin().read_to_string(&mut s)?;
                s
            } else {
                args.clone()
            };
            let mut obj: Value = serde_json::from_str(&raw).context("ARGS must be JSON")?;
            let Some(map) = obj.as_object_mut() else {
                bail!("ARGS must be a JSON object");
            };
            map.insert("action".into(), json!(name));
            let action: Action = serde_json::from_value(obj)
                .with_context(|| format!("invalid arguments for '{name}'"))?;
            let ctx = Ctx {
                actor: cli.actor.clone(),
                group_id: group.clone(),
                dry_run: *dry_run,
            };
            let mut book = open(&cli)?;
            print(&book.apply(&ctx, action)?)
        }
        Command::Query { sql } => print(&open(&cli)?.query(sql)?.rows),
        Command::Balances => print(
            &open(&cli)?
                .query("SELECT * FROM v_balances WHERE archived = 0 ORDER BY kind, account_name")?
                .rows,
        ),
        Command::Undo { change, group } => {
            let target = match (change, group) {
                (Some(id), _) => UndoTarget::Change(*id),
                (_, Some(g)) => UndoTarget::Group(g.clone()),
                _ => UndoTarget::Last,
            };
            let mut book = open(&cli)?;
            let undone = book.undo(&Ctx::new(cli.actor.clone()), target)?;
            print(&json!({ "undone": undone }))
        }
        Command::Log { limit } => print(&open(&cli)?.changes(*limit)?),
    }
}
