//! One-time import of a GnuCash book (XML, compressed or not) into a new
//! Nestegg book, through the core's ordinary actions so the whole import is
//! one undoable group. Afterwards every account's balance is checked against
//! the GnuCash splits, and the import is rolled back if any differs.

use std::collections::{BTreeMap, HashMap};
use std::io::Read;

use anyhow::{anyhow, bail, Context, Result};
use nestegg_core::{Action, Book, Ctx};
use serde::Serialize;
use serde_json::{json, Value};

pub mod read;

pub use read::{read, Account, GnuCash, Split, Txn};

/// What the import did, or would do for a dry run.
#[derive(Serialize, Debug)]
pub struct Report {
    pub dry_run: bool,
    pub group: String,
    pub currency: String,
    pub first_date: Option<String>,
    pub last_date: Option<String>,
    pub accounts_created: usize,
    pub accounts_archived: Vec<String>,
    pub transactions_created: usize,
    pub cleared_postings: usize,
    /// Transactions GnuCash had in an Imbalance or Orphan account; they are
    /// in Nestegg's Uncategorized now.
    pub uncategorized_transactions: usize,
    pub skipped: Vec<String>,
    pub notes: Vec<String>,
    /// Every account's balance equals the sum of its GnuCash splits.
    pub balances_match: bool,
    /// GnuCash account path -> Nestegg account id.
    pub accounts: BTreeMap<String, i64>,
}

/// Decompress if needed, refuse formats we don't read, and parse.
pub fn read_file(bytes: &[u8]) -> Result<GnuCash> {
    if bytes.starts_with(b"SQLite format 3\0") {
        bail!(
            "this is a GnuCash SQLite book, which Nestegg can't read yet. In GnuCash, use \
             File > Save As, choose the \"xml\" data format, and import that file"
        );
    }
    let text = if bytes.starts_with(&[0x1f, 0x8b]) {
        let mut s = String::new();
        flate2::read::GzDecoder::new(bytes)
            .read_to_string(&mut s)
            .context("decompressing the GnuCash file")?;
        s
    } else {
        String::from_utf8(bytes.to_vec()).context("the GnuCash file is not UTF-8 text")?
    };
    read(&text)
}

fn kind(gnucash_type: &str) -> Option<&'static str> {
    Some(match gnucash_type {
        "BANK" | "CASH" | "ASSET" | "RECEIVABLE" => "asset",
        "CREDIT" | "LIABILITY" | "PAYABLE" => "liability",
        "INCOME" => "income",
        "EXPENSE" => "expense",
        "EQUITY" => "equity",
        _ => return None, // ROOT, STOCK, MUTUAL, TRADING
    })
}

/// GnuCash's own "no category" accounts, made when a transaction doesn't balance.
fn is_suspense(a: &Account, root: Option<&str>) -> bool {
    a.parent.as_deref() == root && (a.name.starts_with("Imbalance-") || a.name.starts_with("Orphan-"))
}

fn cents(n: i64, d: i64, what: impl Fn() -> String) -> Result<i64> {
    if d == 0 || (n as i128 * 100) % d as i128 != 0 {
        bail!("{}: {n}/{d} is not a whole number of cents", what());
    }
    Ok((n as i128 * 100 / d as i128) as i64)
}

/// Import `g` into `book`, which must have no transactions or accounts of its
/// own yet. With `dry_run`, everything is rolled back after the checks.
pub fn import(book: &mut Book, g: &GnuCash, ctx: &Ctx, dry_run: bool) -> Result<Report> {
    let count = |book: &Book, sql: &str| -> Result<i64> {
        Ok(book.query(sql)?.rows[0]["n"].as_i64().unwrap_or(0))
    };
    let existing = count(book, "SELECT COUNT(*) AS n FROM v_transactions")?
        + count(book, "SELECT COUNT(*) AS n FROM v_accounts WHERE system_key IS NULL")?;
    if existing > 0 {
        bail!(
            "this book already has accounts or transactions; import GnuCash into a new book, \
             e.g. `nestegg --book ~/nestegg-from-gnucash.sqlite import-gnucash <file>`"
        );
    }
    let uncategorized = book.query("SELECT id FROM v_accounts WHERE system_key = 'uncategorized'")?.rows[0]["id"]
        .as_i64()
        .ok_or_else(|| anyhow!("the book has no Uncategorized account"))?;

    let by_guid: HashMap<&str, &Account> = g.accounts.iter().map(|a| (a.guid.as_str(), a)).collect();
    let root = g.accounts.iter().find(|a| a.kind == "ROOT").map(|a| a.guid.as_str());
    let path = |guid: &str| -> String {
        let mut names = Vec::new();
        let mut cur = by_guid.get(guid).copied();
        while let Some(a) = cur {
            if a.kind == "ROOT" {
                break;
            }
            names.push(a.name.as_str());
            cur = a.parent.as_deref().and_then(|p| by_guid.get(p).copied());
        }
        names.reverse();
        names.join(":")
    };
    let mut used: HashMap<&str, usize> = HashMap::new();
    for t in &g.transactions {
        for s in &t.splits {
            *used.entry(s.account.as_str()).or_default() += 1;
        }
    }

    // Which accounts become what. Problems with used accounts stop the import;
    // unused accounts we can't represent are skipped.
    let mut skipped = Vec::new();
    let mut problems = Vec::new();
    let mut importable: Vec<&Account> = Vec::new();
    for a in &g.accounts {
        if a.kind == "ROOT" || is_suspense(a, root) {
            continue;
        }
        let why = match kind(&a.kind) {
            None => Some(format!("{} accounts aren't supported", a.kind)),
            Some(_) if a.commodity != g.currency => {
                Some(format!("in {}; a Nestegg book has one currency ({})", a.commodity, g.currency))
            }
            Some(_) => None,
        };
        match why {
            Some(why) if used.contains_key(a.guid.as_str()) => problems.push(format!("{}: {why}", path(&a.guid))),
            Some(why) => skipped.push(format!("{} (no transactions): {why}", path(&a.guid))),
            None => importable.push(a),
        }
    }
    let mut notes = Vec::new();
    let mut txns = Vec::new(); // (date, payee, memo, postings)
    let mut uncategorized_txns = 0;
    let mut cleared = 0;
    let suspense = |guid: &str| by_guid.get(guid).is_some_and(|a| is_suspense(a, root));
    for t in &g.transactions {
        let what = || format!("transaction on {} \"{}\"", t.date, t.description.trim());
        if t.currency != g.currency {
            problems.push(format!("{}: in {}", what(), t.currency));
            continue;
        }
        let mut postings = Vec::new();
        for s in &t.splits {
            if s.value != s.quantity && cents(s.value.0, s.value.1, what).ok() != cents(s.quantity.0, s.quantity.1, what).ok() {
                problems.push(format!("{}: a split's value and quantity differ (a currency or stock trade)", what()));
                break;
            }
            let amount = match cents(s.value.0, s.value.1, what) {
                Ok(c) => c,
                Err(e) => {
                    problems.push(e.to_string());
                    break;
                }
            };
            let is_cleared = matches!(s.reconciled, 'c' | 'y');
            cleared += usize::from(is_cleared);
            postings.push((s.account.clone(), amount, s.memo.clone(), is_cleared));
        }
        if postings.iter().all(|p| p.1 == 0) {
            notes.push(format!("{}: all amounts are zero; not imported", what()));
            continue;
        }
        if t.splits.iter().any(|s| suspense(&s.account)) {
            uncategorized_txns += 1;
        }
        let memo = match (&t.num, &t.notes) {
            (Some(n), Some(m)) => Some(format!("No. {n}: {m}")),
            (Some(n), None) => Some(format!("No. {n}")),
            (None, m) => m.clone(),
        };
        txns.push((t.date.clone(), t.description.trim().to_string(), memo, postings));
    }
    if !problems.is_empty() {
        bail!("can't import this book:\n- {}", problems.join("\n- "));
    }
    let actions_ignored = g.transactions.iter().flat_map(|t| &t.splits).filter(|s| s.action.is_some()).count();
    if actions_ignored > 0 {
        notes.push(format!("{actions_ignored} split action fields (GnuCash's \"Action\" column) were not imported"));
    }
    if !g.budgets.is_empty() {
        notes.push(format!(
            "GnuCash budgets with amounts ({}) were not imported; set targets on the Budget page",
            g.budgets.join(", ")
        ));
    }
    if g.empty_budgets > 0 {
        notes.push(format!("{} empty GnuCash budget(s) skipped", g.empty_budgets));
    }
    if g.scheduled > 0 {
        notes.push(format!("{} scheduled transactions were not imported", g.scheduled));
    }
    if g.prices > 0 {
        notes.push(format!("{} prices were not imported", g.prices));
    }
    if g.business > 0 {
        notes.push(format!("{} business records (customers, invoices, ...) were not imported", g.business));
    }

    let mut dates: Vec<&String> = txns.iter().map(|t| &t.0).collect();
    dates.sort();
    let group = ctx.group_id.clone().unwrap_or_default();
    let ctx = ctx.clone();

    book.all_or_nothing(!dry_run, |book| -> Result<Report> {
        let apply = |book: &mut Book, v: Value| -> Result<Value> {
            let action: Action = serde_json::from_value(v)?;
            Ok(book.apply(&ctx, action)?.result)
        };
        // Parents before children; an account whose parent was skipped goes
        // under the nearest imported ancestor.
        let mut ids: HashMap<String, i64> = HashMap::new();
        let mut accounts = BTreeMap::new();
        let mut pending: Vec<&Account> = importable.clone();
        pending.sort_by_key(|a| path(&a.guid));
        let importable_guids: std::collections::HashSet<&str> = importable.iter().map(|a| a.guid.as_str()).collect();
        let nearest = |a: &Account| -> Option<String> {
            let mut p = a.parent.clone();
            while let Some(guid) = p {
                if importable_guids.contains(guid.as_str()) {
                    return Some(guid);
                }
                p = by_guid.get(guid.as_str()).and_then(|x| x.parent.clone());
            }
            None
        };
        while !pending.is_empty() {
            let before = pending.len();
            let mut rest = Vec::new();
            for a in pending {
                let parent = nearest(a);
                match parent.as_ref().map(|p| ids.get(p)) {
                    Some(None) => rest.push(a), // parent not created yet
                    other => {
                        let parent_id = other.flatten().copied();
                        let r = apply(book, json!({"action": "account.create", "name": a.name, "kind": kind(&a.kind), "parent_id": parent_id}))?;
                        let id = r["id"].as_i64().ok_or_else(|| anyhow!("account.create returned no id"))?;
                        ids.insert(a.guid.clone(), id);
                        accounts.insert(path(&a.guid), id);
                    }
                }
            }
            if rest.len() == before {
                bail!("the GnuCash account tree has a loop");
            }
            pending = rest;
        }
        let id_of = |guid: &str| -> Result<i64> {
            if suspense(guid) {
                return Ok(uncategorized);
            }
            ids.get(guid).copied().ok_or_else(|| anyhow!("split in unknown account {guid}"))
        };
        for (date, payee, memo, postings) in &txns {
            let postings: Vec<Value> = postings
                .iter()
                .map(|(acct, cents, memo, cleared)| {
                    Ok(json!({"account_id": id_of(acct)?, "amount_cents": cents, "memo": memo, "cleared": cleared}))
                })
                .collect::<Result<_>>()?;
            apply(book, json!({"action": "transaction.create", "date": date, "payee": payee, "memo": memo, "postings": postings}))
                .with_context(|| format!("transaction on {date} \"{payee}\""))?;
        }
        // Archive hidden accounts last: archived accounts take no postings.
        let mut archived = Vec::new();
        for a in &importable {
            if a.hidden {
                apply(book, json!({"action": "account.archive", "id": ids[&a.guid]}))?;
                archived.push(path(&a.guid));
            }
        }

        // Every balance must equal the sum of its GnuCash splits.
        let mut expected: HashMap<i64, i64> = HashMap::new();
        for t in &g.transactions {
            for s in &t.splits {
                if let Ok(id) = id_of(&s.account) {
                    *expected.entry(id).or_default() += cents(s.value.0, s.value.1, String::new).unwrap_or(0);
                }
            }
        }
        let mut mismatches = Vec::new();
        for row in book.query("SELECT account_id, account_name, balance_cents FROM v_balances")?.rows {
            let id = row["account_id"].as_i64().unwrap_or(0);
            let got = row["balance_cents"].as_i64().unwrap_or(0);
            let want = expected.get(&id).copied().unwrap_or(0);
            if got != want {
                mismatches.push(format!("{}: Nestegg {got}, GnuCash {want} cents", row["account_name"]));
            }
        }
        if !mismatches.is_empty() {
            bail!("balances don't match GnuCash, so nothing was imported:\n- {}", mismatches.join("\n- "));
        }
        Ok(Report {
            dry_run,
            group: group.clone(),
            currency: g.currency.clone(),
            first_date: dates.first().map(|d| d.to_string()),
            last_date: dates.last().map(|d| d.to_string()),
            accounts_created: ids.len(),
            accounts_archived: archived,
            transactions_created: txns.len(),
            cleared_postings: cleared,
            uncategorized_transactions: uncategorized_txns,
            skipped: skipped.clone(),
            notes: notes.clone(),
            balances_match: true,
            accounts,
        })
    })
}
