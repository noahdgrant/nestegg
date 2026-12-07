//! First run: what a new book needs, creating its starting accounts in one
//! step, and importing a GnuCash book from the browser.

use nestegg_core::{Action, Book, Ctx};
use nestegg_plugins::Host;
use serde::Deserialize;
use serde_json::{Value, json};

/// A book with no transactions and no accounts of its own yet (only the
/// built-in Uncategorized): the app offers to set it up.
pub fn needs_setup(book: &Book) -> bool {
    book.query(
        "SELECT NOT EXISTS (SELECT 1 FROM v_transactions)
            AND NOT EXISTS (SELECT 1 FROM v_accounts WHERE system_key IS NULL) AS fresh",
    )
    .ok()
    .and_then(|r| r.rows.first().and_then(|row| row["fresh"].as_i64()))
        == Some(1)
}

#[derive(Deserialize)]
pub struct NewAccount {
    pub name: String,
    pub kind: String,
    #[serde(default)]
    pub currency: Option<String>,
}

fn group(prefix: &str) -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("{prefix}-{secs}")
}

/// Create the starting accounts: all of them or, if one fails, none. One
/// undo group.
pub fn create_accounts(host: &mut Host, accounts: Vec<NewAccount>) -> Result<Value, String> {
    if accounts.is_empty() {
        return Err("pick at least one account".into());
    }
    let ctx = Ctx {
        group_id: Some(group("setup")),
        ..Ctx::user()
    };
    let mut book = host.book();
    book.begin_unit().map_err(|e| e.to_string())?;
    let mut ids = Vec::new();
    for a in accounts {
        let action: Result<Action, _> = serde_json::from_value(json!({
            "action": "account.create",
            "name": a.name.trim(),
            "kind": a.kind,
            "currency": a.currency,
        }));
        let result = action
            .map_err(|e| e.to_string())
            .and_then(|action| book.apply(&ctx, action).map_err(|e| e.to_string()));
        match result {
            Ok(applied) => ids.push(applied.result["id"].clone()),
            Err(e) => {
                book.end_unit(false).map_err(|e| e.to_string())?;
                return Err(format!("{}: {e}", a.name.trim()));
            }
        }
    }
    book.end_unit(true).map_err(|e| e.to_string())?;
    Ok(json!({ "ids": ids, "group": ctx.group_id }))
}

/// Import a GnuCash file into the (new, empty) book; with `dry_run`, only
/// report what would happen.
pub fn import_gnucash(host: &mut Host, bytes: &[u8], dry_run: bool) -> Result<Value, String> {
    let g = nestegg_gnucash::read_file(bytes).map_err(|e| format!("{e:#}"))?;
    let ctx = Ctx {
        group_id: Some(group("gnucash-import")),
        ..Ctx::user()
    };
    let mut book = host.book();
    let report =
        nestegg_gnucash::import(&mut book, &g, &ctx, dry_run).map_err(|e| format!("{e:#}"))?;
    serde_json::to_value(report).map_err(|e| e.to_string())
}
