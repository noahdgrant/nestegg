//! `nestegg mcp`: a Model Context Protocol server over stdio, so chat apps
//! (the Claude and ChatGPT desktop apps) can use Nestegg without a terminal.
//!
//! It offers the CLI's everyday commands as tools, with the same validation,
//! dry runs, undo groups and change log. Changes are made as the `agent`
//! actor. Messages are newline-delimited JSON-RPC 2.0 on stdin and stdout;
//! anything else Nestegg prints goes to stderr.

use std::io::{BufRead, Write};

use anyhow::{Context, Result, bail};
use nestegg_core::{Action, Ctx, UndoTarget, backup};
use serde_json::{Value, json};

use crate::Cli;

/// Protocol versions this server speaks, newest first.
const VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// The most rows `query` returns; more would flood the chat.
const MAX_ROWS: usize = 500;

const INSTRUCTIONS: &str = "Nestegg is the person's household finance app: their accounts, \
transactions, budgets and goals. Call the `guide` tool once before anything else; it explains \
the data, how amounts are stored, and every action and plugin command. Read with `query` and \
`balances`. Change data only with `action`, `run`, `import` and `undo`, passing one `group` per \
request so it can be undone, and `dry_run: true` first for bulk changes.";

pub fn serve(cli: &Cli, input: impl BufRead, mut output: impl Write) -> Result<()> {
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(Value::Array(batch)) => {
                let replies: Vec<Value> =
                    batch.into_iter().filter_map(|m| handle(cli, m)).collect();
                (!replies.is_empty()).then(|| Value::Array(replies))
            }
            Ok(msg) => handle(cli, msg),
            Err(e) => Some(error(Value::Null, -32700, &format!("parse error: {e}"))),
        };
        if let Some(reply) = reply {
            writeln!(output, "{}", serde_json::to_string(&reply)?)?;
            output.flush()?;
        }
    }
    Ok(())
}

/// The reply to one message, or None for notifications and replies.
fn handle(cli: &Cli, msg: Value) -> Option<Value> {
    let id = msg.get("id").cloned()?;
    let Some(method) = msg.get("method").and_then(Value::as_str) else {
        // A reply to something we never sent; nothing to answer.
        return None;
    };
    let params = msg.get("params").cloned().unwrap_or(json!({}));
    let result = match method {
        "initialize" => {
            let asked = params.get("protocolVersion").and_then(Value::as_str);
            let version = asked
                .filter(|v| VERSIONS.contains(v))
                .unwrap_or(VERSIONS[0]);
            json!({
                "protocolVersion": version,
                "capabilities": { "tools": { "listChanged": false } },
                "serverInfo": {
                    "name": "nestegg",
                    "title": "Nestegg",
                    "version": env!("CARGO_PKG_VERSION"),
                },
                "instructions": INSTRUCTIONS,
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tools() }),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            if !tools().iter().any(|t| t["name"] == name) {
                return Some(error(id, -32602, &format!("unknown tool '{name}'")));
            }
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            // A failed call is a result the model can read and act on, not a
            // protocol error.
            match call(cli, name, &args) {
                Ok(text) => {
                    json!({ "content": [{ "type": "text", "text": text }], "isError": false })
                }
                Err(e) => json!({
                    "content": [{ "type": "text", "text": format!("Error: {e:#}") }],
                    "isError": true,
                }),
            }
        }
        _ => return Some(error(id, -32601, &format!("method '{method}' not found"))),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn tools() -> Vec<Value> {
    let group = json!({
        "type": "string",
        "description": "One id for everything done for one request, so `undo` can revert it all.",
    });
    let dry_run = json!({
        "type": "boolean",
        "description": "Do it, report what would happen, then roll it all back.",
    });
    let read_only = json!({ "readOnlyHint": true, "openWorldHint": false });
    let writes = json!({ "readOnlyHint": false, "destructiveHint": false, "openWorldHint": false });
    vec![
        json!({
            "name": "guide",
            "title": "Read the Nestegg guide",
            "description": "How the person's book is laid out: rules for amounts and signs, every action and plugin command, and every view with its columns. Read it before using the other tools.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": read_only,
        }),
        json!({
            "name": "query",
            "title": "Query the book",
            "description": format!("Run read-only SQL (SQLite) over Nestegg's views (listed in the guide). Returns rows as JSON, at most {MAX_ROWS}."),
            "inputSchema": {
                "type": "object",
                "properties": { "sql": { "type": "string" } },
                "required": ["sql"],
            },
            "annotations": read_only,
        }),
        json!({
            "name": "balances",
            "title": "Account balances",
            "description": "The balance of every open account and category.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": read_only,
        }),
        json!({
            "name": "action",
            "title": "Change the book",
            "description": "Apply one core action, such as creating an account, adding a transaction or setting a category. The guide lists each action with example args.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string", "enum": Action::NAMES },
                    "args": { "type": "object", "description": "The action's arguments." },
                    "dry_run": dry_run,
                    "group": group,
                },
                "required": ["name", "args"],
            },
            "annotations": writes,
        }),
        json!({
            "name": "run",
            "title": "Run a plugin command",
            "description": "Run a plugin's command, such as the budget summary or approving imported transactions. The guide lists each plugin's commands.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "plugin": { "type": "string" },
                    "command": { "type": "string" },
                    "args": { "type": "object" },
                    "dry_run": dry_run,
                    "group": group,
                },
                "required": ["plugin", "command"],
            },
            "annotations": writes,
        }),
        json!({
            "name": "import",
            "title": "Import a bank CSV",
            "description": "Import a bank's CSV export into an account. Give `file` (a path on this computer) or `text` (the CSV itself). An account's first import needs `mapping`: which columns hold the date, payee and amount, such as {\"date\": \"Date\", \"payee\": \"Description\", \"amount\": \"Amount\"}; the error without one lists the columns found.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "account": { "type": "integer", "description": "The account's id." },
                    "file": { "type": "string" },
                    "text": { "type": "string" },
                    "name": { "type": "string", "description": "The file's name, when giving `text`." },
                    "mapping": { "type": "object" },
                    "parser": { "type": "string", "description": "Parser plugin id; defaults to generic-csv." },
                    "dry_run": dry_run,
                    "group": group,
                },
                "required": ["account"],
            },
            "annotations": writes,
        }),
        json!({
            "name": "log",
            "title": "Recent changes",
            "description": "Recent changes to the book, newest first, with who made them and their group ids.",
            "inputSchema": {
                "type": "object",
                "properties": { "limit": { "type": "integer", "minimum": 1 } },
            },
            "annotations": read_only,
        }),
        json!({
            "name": "undo",
            "title": "Undo changes",
            "description": "Undo every change in a group, one change by id, or (with neither) the last change's group.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "group": { "type": "string" },
                    "change": { "type": "integer" },
                },
            },
            "annotations": writes,
        }),
        json!({
            "name": "backup",
            "title": "Back up the book",
            "description": "Save a copy of the book in its backups folder now, and return its path.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false },
        }),
    ]
}

fn call(cli: &Cli, tool: &str, args: &Value) -> Result<String> {
    let text = |k: &str| args.get(k).and_then(Value::as_str);
    let object = |k: &str| -> Result<Value> {
        match args.get(k) {
            None | Some(Value::Null) => Ok(json!({})),
            Some(v @ Value::Object(_)) => Ok(v.clone()),
            Some(_) => bail!("`{k}` must be an object"),
        }
    };
    let ctx = || Ctx {
        // Changes from a chat are the agent's, unless NESTEGG_ACTOR says otherwise.
        actor: if cli.actor == "user" {
            "agent".into()
        } else {
            cli.actor.clone()
        },
        group_id: text("group")
            .map(String::from)
            .or_else(|| cli.group.clone()),
        dry_run: args
            .get("dry_run")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    };
    let out = match tool {
        "guide" => {
            let host = cli.open_host()?;
            let book = cli.book_path()?;
            let port = std::env::var("NESTEGG_PORT")
                .ok()
                .and_then(|p| p.parse().ok())
                .unwrap_or(7420);
            return Ok(nestegg_server::chat_guide(
                &host,
                &nestegg_server::GuidePaths {
                    book: &book,
                    config_dir: &cli.config_dir()?,
                    port,
                },
            ));
        }
        "query" => {
            let sql = text("sql").context("`sql` is required")?;
            let mut rows = cli.open_book()?.query(sql)?.rows;
            if rows.len() > MAX_ROWS {
                let total = rows.len();
                rows.truncate(MAX_ROWS);
                json!({ "rows": rows, "note": format!("showing {MAX_ROWS} of {total} rows; narrow the query or add LIMIT") })
            } else {
                json!(rows)
            }
        }
        "balances" => json!(
            cli.open_book()?
                .query("SELECT * FROM v_balances WHERE archived = 0 ORDER BY kind, account_name")?
                .rows
        ),
        "action" => {
            let name = text("name").context("`name` is required")?;
            let mut obj = object("args")?;
            obj.as_object_mut()
                .expect("checked object")
                .insert("action".into(), json!(name));
            let action: Action = serde_json::from_value(obj)
                .with_context(|| format!("invalid args for '{name}'; the guide has an example"))?;
            json!(cli.open_host()?.apply(ctx(), action)?)
        }
        "run" => {
            let plugin = text("plugin").context("`plugin` is required")?;
            let command = text("command").context("`command` is required")?;
            json!(
                cli.open_host()?
                    .command(ctx(), plugin, command, object("args")?)?
            )
        }
        "import" => {
            let account = args
                .get("account")
                .and_then(Value::as_i64)
                .context("`account` (an account id) is required")?;
            let (name, body) = match (text("file"), text("text")) {
                (Some(path), _) => {
                    let path = std::path::Path::new(path);
                    let body = std::fs::read_to_string(path)
                        .with_context(|| format!("reading {}", path.display()))?;
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    (name, body)
                }
                (None, Some(body)) => (
                    text("name").unwrap_or("pasted.csv").to_string(),
                    body.to_string(),
                ),
                (None, None) => bail!("give `file` (a path) or `text` (the CSV)"),
            };
            let mut options = json!({});
            if args.get("mapping").is_some_and(|m| !m.is_null()) {
                options["mapping"] = object("mapping")?;
            }
            let parser = text("parser").unwrap_or("generic-csv");
            json!(
                cli.open_host()?
                    .import_file(ctx(), account, parser, &name, &body, options)?
            )
        }
        "log" => {
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(20) as usize;
            json!(cli.open_book()?.changes(limit)?)
        }
        "undo" => {
            let target = match (args.get("change").and_then(Value::as_i64), text("group")) {
                (Some(id), _) => UndoTarget::Change(id),
                (None, Some(g)) => UndoTarget::Group(g.to_string()),
                (None, None) => UndoTarget::Last,
            };
            let mut ctx = ctx();
            ctx.group_id = None;
            json!({ "undone": cli.open_book()?.undo(&ctx, target)? })
        }
        "backup" => {
            let book_path = cli.book_path()?;
            let (book, _) = backup::open_upgrading(&book_path, &backup::dir_for(&book_path))?;
            let dir = backup::dir_for(&book_path);
            let path = backup::take(&book, &dir, None)?;
            let keep = nestegg_server::settings::backups_kept(&cli.config_dir()?)?;
            backup::prune(&dir, keep.max(1))?;
            json!({ "backup": path })
        }
        _ => unreachable!("checked against tools()"),
    };
    Ok(serde_json::to_string_pretty(&out)?)
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;

    fn cli(name: &str) -> Cli {
        let dir = std::env::temp_dir().join(format!("nestegg-mcp-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Cli::parse_from([
            "nestegg".into(),
            "--book".into(),
            dir.join("book.sqlite").into_os_string(),
            "--config".into(),
            dir.join("config").into_os_string(),
            "--actor".into(),
            "user".into(),
            "mcp".into(),
        ])
    }

    /// Send messages, one per line, and return the replies.
    fn session(cli: &Cli, messages: &[Value]) -> Vec<Value> {
        let input: String = messages.iter().map(|m| format!("{m}\n")).collect();
        let mut out = Vec::new();
        serve(cli, input.as_bytes(), &mut out).unwrap();
        String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    fn call_msg(id: i64, name: &str, arguments: Value) -> Value {
        json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": arguments}})
    }

    /// The text a tool call returned, and whether it was an error.
    fn text_of(reply: &Value) -> (String, bool) {
        let r = &reply["result"];
        (
            r["content"][0]["text"].as_str().unwrap().to_string(),
            r["isError"] == true,
        )
    }

    #[test]
    fn handshake_lists_tools_and_ignores_notifications() {
        let cli = cli("handshake");
        let replies = session(
            &cli,
            &[
                json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}}),
                json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
                json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
                json!({"jsonrpc": "2.0", "id": 3, "method": "ping"}),
                json!({"jsonrpc": "2.0", "id": 4, "method": "resources/list"}),
                call_msg(5, "nope", json!({})),
            ],
        );
        assert_eq!(
            replies.len(),
            5,
            "the notification gets no reply: {replies:?}"
        );
        assert_eq!(replies[0]["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(replies[0]["result"]["serverInfo"]["name"], "nestegg");
        let names: Vec<&str> = replies[1]["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "guide", "query", "balances", "action", "run", "import", "log", "undo", "backup"
            ]
        );
        assert_eq!(replies[2]["result"], json!({}));
        assert_eq!(replies[3]["error"]["code"], -32601);
        assert_eq!(replies[4]["error"]["code"], -32602);

        // An unknown version gets the newest one this server speaks.
        let r = session(
            &cli,
            &[
                json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "1999-01-01"}}),
            ],
        );
        assert_eq!(r[0]["result"]["protocolVersion"], VERSIONS[0]);
    }

    #[test]
    fn changes_are_the_agents_and_undo_by_group() {
        let cli = cli("changes");
        let replies = session(
            &cli,
            &[
                call_msg(
                    1,
                    "action",
                    json!({"name": "account.create", "args": {"name": "Chequing", "kind": "asset"}, "group": "req-1"}),
                ),
                call_msg(
                    2,
                    "import",
                    json!({
                        "account": 2,
                        "text": "Date,Desc,Amt\n2026-12-01,Coffee,-4.50\n2026-12-02,Groceries,-82.10\n",
                        "mapping": {"date": "Date", "payee": "Desc", "amount": "Amt"},
                        "group": "req-1",
                    }),
                ),
                call_msg(
                    3,
                    "query",
                    json!({"sql": "SELECT SUM(amount_cents) AS cents FROM v_transactions"}),
                ),
                call_msg(4, "log", json!({"limit": 50})),
                call_msg(5, "undo", json!({"group": "req-1"})),
                call_msg(
                    6,
                    "query",
                    json!({"sql": "SELECT COUNT(*) AS n FROM v_accounts WHERE name = 'Chequing'"}),
                ),
                call_msg(
                    7,
                    "action",
                    json!({"name": "account.create", "args": {"kind": "asset"}}),
                ),
                call_msg(8, "query", json!({"sql": "DELETE FROM accounts"})),
            ],
        );
        for r in &replies[..6] {
            let (text, err) = text_of(r);
            assert!(!err, "{text}");
        }
        let sum: Value = serde_json::from_str(&text_of(&replies[2]).0).unwrap();
        assert_eq!(sum[0]["cents"], -8660);
        let log: Vec<Value> = serde_json::from_str(&text_of(&replies[3]).0).unwrap();
        assert!(!log.is_empty());
        // The tools' changes are the agent's; plugins reacting to them are
        // their own, in the same group.
        let create = log
            .iter()
            .find(|c| c["action"] == "account.create")
            .unwrap();
        assert_eq!(create["actor"], "agent");
        for change in &log {
            let actor = change["actor"].as_str().unwrap();
            assert!(actor == "agent" || actor.starts_with("plugin:"), "{change}");
            assert_eq!(change["group_id"], "req-1", "{change}");
        }
        let n: Value = serde_json::from_str(&text_of(&replies[5]).0).unwrap();
        assert_eq!(n[0]["n"], 0, "undo removed the account");

        // Mistakes come back as tool errors the model can read.
        let (text, err) = text_of(&replies[6]);
        assert!(
            err && text.contains("invalid args for 'account.create'"),
            "{text}"
        );
        let (text, err) = text_of(&replies[7]);
        assert!(err, "queries are read-only: {text}");
    }

    #[test]
    fn dry_runs_change_nothing_and_big_queries_are_cut() {
        let cli = cli("dry");
        let replies = session(
            &cli,
            &[
                call_msg(
                    1,
                    "action",
                    json!({"name": "account.create", "args": {"name": "Savings", "kind": "asset"}, "dry_run": true}),
                ),
                call_msg(
                    2,
                    "query",
                    json!({"sql": "SELECT COUNT(*) AS n FROM v_accounts WHERE name = 'Savings'"}),
                ),
                call_msg(
                    3,
                    "query",
                    json!({"sql": "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 600) SELECT i FROM n"}),
                ),
                call_msg(4, "guide", json!({})),
            ],
        );
        let (text, err) = text_of(&replies[0]);
        assert!(!err && text.contains("\"dry_run\": true"), "{text}");
        let n: Value = serde_json::from_str(&text_of(&replies[1]).0).unwrap();
        assert_eq!(n[0]["n"], 0);
        let big: Value = serde_json::from_str(&text_of(&replies[2]).0).unwrap();
        assert_eq!(big["rows"].as_array().unwrap().len(), MAX_ROWS);
        assert!(big["note"].as_str().unwrap().contains("of 600 rows"));
        let (guide, err) = text_of(&replies[3]);
        assert!(!err);
        assert!(guide.starts_with("# Nestegg guide for chat apps"));
        assert!(guide.contains("`account.create`"));
        assert!(
            guide.contains("`import-review`"),
            "plugin commands are listed"
        );
        assert!(!guide.contains("{{"), "every placeholder is filled");
    }
}
