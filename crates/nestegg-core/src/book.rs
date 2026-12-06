use std::path::Path;

use chrono::{NaiveDate, Utc};
use rusqlite::types::ValueRef;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::actions::{Action, Body, TxnInput};
use crate::error::{Error, Result};
use crate::model::{Account, AccountKind, Posting, Transaction};
use crate::schema;

/// Who is making a change and how.
#[derive(Clone, Debug)]
pub struct Ctx {
    /// `user`, `agent` or `mod:<id>`.
    pub actor: String,
    /// Changes sharing a group undo together.
    pub group_id: Option<String>,
    /// Run the action and report the result, then roll it back.
    pub dry_run: bool,
}

impl Ctx {
    pub fn new(actor: impl Into<String>) -> Self {
        Ctx {
            actor: actor.into(),
            group_id: None,
            dry_run: false,
        }
    }

    pub fn user() -> Self {
        Ctx::new("user")
    }
}

#[derive(Serialize, Debug)]
pub struct Applied {
    /// `None` for a dry run.
    pub change_id: Option<i64>,
    pub dry_run: bool,
    pub result: Value,
}

#[derive(Serialize, Debug)]
pub struct QueryResult {
    pub columns: Vec<String>,
    pub rows: Vec<Map<String, Value>>,
}

#[derive(Serialize, Debug)]
pub struct Change {
    pub id: i64,
    pub at: String,
    pub actor: String,
    pub action: String,
    pub args: Value,
    pub group_id: Option<String>,
    pub undone_by: Option<i64>,
}

#[derive(Clone, Debug)]
pub enum UndoTarget {
    /// The most recent change that has not been undone, with its whole group.
    Last,
    Change(i64),
    Group(String),
}

/// How to reverse one change. Stored as JSON in the change log.
#[derive(Serialize, Deserialize, Debug)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Inverse {
    DeleteAccount { id: i64 },
    RestoreAccount { account: Account },
    DeleteTransaction { id: i64 },
    RestoreTransaction { transaction: Transaction },
}

pub struct Book {
    conn: Connection,
}

impl Book {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(mut conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "foreign_keys", true)?;
        schema::migrate(&mut conn)?;
        Ok(Book { conn })
    }

    // ---- actions -------------------------------------------------------

    pub fn apply(&mut self, ctx: &Ctx, action: Action) -> Result<Applied> {
        let tx = self.conn.transaction()?;
        let (result, inverse) = exec(&tx, &action)?;
        let change_id = log_change(
            &tx,
            ctx,
            action.name(),
            &serde_json::to_value(&action)?,
            &inverse,
        )?;
        if ctx.dry_run {
            tx.rollback()?;
            Ok(Applied {
                change_id: None,
                dry_run: true,
                result,
            })
        } else {
            tx.commit()?;
            Ok(Applied {
                change_id: Some(change_id),
                dry_run: false,
                result,
            })
        }
    }

    /// Reverse changes. Returns the ids of the changes undone.
    ///
    /// Undo restores the state recorded at the time of each change, so undoing
    /// an older change after later edits to the same record overwrites them.
    pub fn undo(&mut self, ctx: &Ctx, target: UndoTarget) -> Result<Vec<i64>> {
        let tx = self.conn.transaction()?;
        let ids = undo_targets(&tx, &target)?;
        if ids.is_empty() {
            return Err(Error::NothingToUndo);
        }
        // Newest first, each change's ops in reverse order.
        for id in ids.iter().rev() {
            let inverse_json: String = tx.query_row(
                "SELECT inverse_json FROM changes WHERE id = ?1",
                [id],
                |r| r.get(0),
            )?;
            let ops: Vec<Inverse> = serde_json::from_str(&inverse_json)?;
            for op in ops.iter().rev() {
                apply_inverse(&tx, op)?;
            }
        }
        let undo_id = log_change(
            &tx,
            ctx,
            "change.undo",
            &json!({ "changes": ids }),
            &[],
        )?;
        for id in &ids {
            tx.execute(
                "UPDATE changes SET undone_by = ?1 WHERE id = ?2",
                params![undo_id, id],
            )?;
        }
        tx.commit()?;
        Ok(ids)
    }

    // ---- reads ---------------------------------------------------------

    pub fn account(&self, id: i64) -> Result<Account> {
        load_account(&self.conn, id)
    }

    pub fn uncategorized_id(&self) -> Result<i64> {
        uncategorized_id(&self.conn)
    }

    pub fn transaction(&self, id: i64) -> Result<Transaction> {
        load_transaction(&self.conn, id)
    }

    pub fn changes(&self, limit: usize) -> Result<Vec<Change>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, at, actor, action, args_json, group_id, undone_by
             FROM changes ORDER BY id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit as i64], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, Option<i64>>(6)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, at, actor, action, args, group_id, undone_by) = row?;
            out.push(Change {
                id,
                at,
                actor,
                action,
                args: serde_json::from_str(&args)?,
                group_id,
                undone_by,
            });
        }
        Ok(out)
    }

    /// Run a single read-only SQL statement and return the rows as JSON.
    pub fn query(&self, sql: &str) -> Result<QueryResult> {
        let mut stmt = self.conn.prepare(sql)?;
        if !stmt.readonly() {
            return Err(Error::NotReadOnly);
        }
        let columns: Vec<String> = stmt.column_names().map(|c| c.to_string()).collect();
        let mut rows = stmt.query([])?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            let mut obj = Map::new();
            for (i, name) in columns.iter().enumerate() {
                let v = match row.get_ref(i)? {
                    ValueRef::Null => Value::Null,
                    ValueRef::Integer(n) => json!(n),
                    ValueRef::Real(f) => json!(f),
                    ValueRef::Text(t) => json!(String::from_utf8_lossy(t)),
                    ValueRef::Blob(b) => json!(format!("<{} bytes>", b.len())),
                };
                obj.insert(name.clone(), v);
            }
            out.push(obj);
        }
        Ok(QueryResult { columns, rows: out })
    }
}

// ---- action execution ----------------------------------------------------

fn exec(conn: &Connection, action: &Action) -> Result<(Value, Vec<Inverse>)> {
    match action {
        Action::AccountCreate {
            name,
            kind,
            parent_id,
        } => {
            let name = clean_name(name)?;
            if let Some(p) = parent_id {
                load_account(conn, *p)?;
            }
            conn.execute(
                "INSERT INTO accounts (name, kind, parent_id) VALUES (?1, ?2, ?3)",
                params![name, kind.as_str(), parent_id],
            )?;
            let id = conn.last_insert_rowid();
            Ok((json!({ "id": id }), vec![Inverse::DeleteAccount { id }]))
        }
        Action::AccountUpdate {
            id,
            name,
            parent_id,
        } => {
            let before = load_account(conn, *id)?;
            let name = match name {
                Some(n) => clean_name(n)?,
                None => before.name.clone(),
            };
            let parent = match parent_id {
                Some(p) if *p == *id => {
                    return Err(Error::invalid("an account cannot be its own parent"))
                }
                Some(p) => {
                    load_account(conn, *p)?;
                    Some(*p)
                }
                None => before.parent_id,
            };
            conn.execute(
                "UPDATE accounts SET name = ?1, parent_id = ?2 WHERE id = ?3",
                params![name, parent, id],
            )?;
            Ok((
                json!({ "id": id }),
                vec![Inverse::RestoreAccount { account: before }],
            ))
        }
        Action::AccountArchive { id, archived } => {
            let before = load_account(conn, *id)?;
            if before.system_key.is_some() && *archived {
                return Err(Error::invalid(format!(
                    "'{}' is a system account and cannot be archived",
                    before.name
                )));
            }
            conn.execute(
                "UPDATE accounts SET archived = ?1 WHERE id = ?2",
                params![archived, id],
            )?;
            Ok((
                json!({ "id": id }),
                vec![Inverse::RestoreAccount { account: before }],
            ))
        }
        Action::TransactionCreate(input) => {
            let postings = resolve_postings(conn, input)?;
            let id = insert_transaction(conn, None, input, &postings)?;
            Ok((
                json!({ "id": id, "postings": postings }),
                vec![Inverse::DeleteTransaction { id }],
            ))
        }
        Action::TransactionUpdate(update) => {
            let before = load_transaction(conn, update.id)?;
            let postings = resolve_postings(conn, &update.input)?;
            conn.execute(
                "DELETE FROM postings WHERE transaction_id = ?1",
                [update.id],
            )?;
            conn.execute(
                "UPDATE transactions SET date = ?1, payee = ?2, memo = ?3 WHERE id = ?4",
                params![
                    update.input.date.to_string(),
                    update.input.payee,
                    update.input.memo,
                    update.id
                ],
            )?;
            insert_postings(conn, update.id, &postings)?;
            Ok((
                json!({ "id": update.id, "postings": postings }),
                vec![Inverse::RestoreTransaction { transaction: before }],
            ))
        }
        Action::TransactionDelete { id } => {
            let before = load_transaction(conn, *id)?;
            conn.execute("DELETE FROM transactions WHERE id = ?1", [id])?;
            Ok((
                json!({ "id": id }),
                vec![Inverse::RestoreTransaction { transaction: before }],
            ))
        }
    }
}

fn clean_name(name: &str) -> Result<String> {
    let n = name.trim();
    if n.is_empty() {
        return Err(Error::invalid("account name cannot be empty"));
    }
    Ok(n.to_string())
}

/// Turn either input form into postings and check the ledger rules.
fn resolve_postings(conn: &Connection, input: &TxnInput) -> Result<Vec<Posting>> {
    let postings = match input.body()? {
        Body::Postings(p) => p.to_vec(),
        Body::Simple {
            account_id,
            amount_cents,
            category_id,
        } => {
            if amount_cents == 0 {
                return Err(Error::invalid("amount cannot be zero"));
            }
            let category = match category_id {
                Some(c) => c,
                None => uncategorized_id(conn)?,
            };
            if category == account_id {
                return Err(Error::invalid("category must differ from the account"));
            }
            let account = load_account(conn, account_id)?;
            if !matches!(account.kind, AccountKind::Asset | AccountKind::Liability) {
                return Err(Error::invalid(format!(
                    "simple form needs an asset or liability account; '{}' is {}",
                    account.name,
                    account.kind.as_str()
                )));
            }
            vec![
                Posting {
                    account_id,
                    amount_cents,
                    memo: None,
                    cleared: false,
                },
                Posting {
                    account_id: category,
                    amount_cents: -amount_cents,
                    memo: None,
                    cleared: false,
                },
            ]
        }
    };

    if postings.len() < 2 {
        return Err(Error::invalid("a transaction needs at least two postings"));
    }
    let mut sum: i128 = 0;
    for p in &postings {
        sum += p.amount_cents as i128;
        let a = load_account(conn, p.account_id)?;
        if a.archived {
            return Err(Error::invalid(format!("account '{}' is archived", a.name)));
        }
    }
    if sum != 0 {
        return Err(Error::invalid(format!(
            "postings must sum to zero; they sum to {sum} cents"
        )));
    }
    if postings.iter().all(|p| p.amount_cents == 0) {
        return Err(Error::invalid("all postings are zero"));
    }
    Ok(postings)
}

fn insert_transaction(
    conn: &Connection,
    id: Option<i64>,
    input: &TxnInput,
    postings: &[Posting],
) -> Result<i64> {
    conn.execute(
        "INSERT INTO transactions (id, date, payee, memo) VALUES (?1, ?2, ?3, ?4)",
        params![id, input.date.to_string(), input.payee, input.memo],
    )?;
    let id = conn.last_insert_rowid();
    insert_postings(conn, id, postings)?;
    Ok(id)
}

fn insert_postings(conn: &Connection, txn_id: i64, postings: &[Posting]) -> Result<()> {
    let mut stmt = conn.prepare(
        "INSERT INTO postings (transaction_id, account_id, amount_cents, memo, cleared)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for p in postings {
        stmt.execute(params![txn_id, p.account_id, p.amount_cents, p.memo, p.cleared])?;
    }
    Ok(())
}

fn apply_inverse(conn: &Connection, op: &Inverse) -> Result<()> {
    match op {
        Inverse::DeleteAccount { id } => {
            let in_use: i64 = conn.query_row(
                "SELECT COUNT(*) FROM postings WHERE account_id = ?1",
                [id],
                |r| r.get(0),
            )?;
            if in_use > 0 {
                return Err(Error::invalid(format!(
                    "cannot undo: account {id} is used by {in_use} postings; undo those changes first"
                )));
            }
            conn.execute("DELETE FROM accounts WHERE id = ?1", [id])?;
        }
        Inverse::RestoreAccount { account } => {
            conn.execute(
                "UPDATE accounts SET name = ?1, kind = ?2, parent_id = ?3, archived = ?4 WHERE id = ?5",
                params![
                    account.name,
                    account.kind.as_str(),
                    account.parent_id,
                    account.archived,
                    account.id
                ],
            )?;
        }
        Inverse::DeleteTransaction { id } => {
            conn.execute("DELETE FROM transactions WHERE id = ?1", [id])?;
        }
        Inverse::RestoreTransaction { transaction: t } => {
            conn.execute("DELETE FROM transactions WHERE id = ?1", [t.id])?;
            conn.execute(
                "INSERT INTO transactions (id, date, payee, memo, import_row_id)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![t.id, t.date.to_string(), t.payee, t.memo, t.import_row_id],
            )?;
            insert_postings(conn, t.id, &t.postings)?;
        }
    }
    Ok(())
}

fn log_change(
    conn: &Connection,
    ctx: &Ctx,
    action: &str,
    args: &Value,
    inverse: &[Inverse],
) -> Result<i64> {
    conn.execute(
        "INSERT INTO changes (at, actor, action, args_json, inverse_json, group_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            Utc::now().to_rfc3339(),
            ctx.actor,
            action,
            args.to_string(),
            serde_json::to_string(inverse)?,
            ctx.group_id
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

fn undo_targets(conn: &Connection, target: &UndoTarget) -> Result<Vec<i64>> {
    let pending_in_group = |group: &str| -> Result<Vec<i64>> {
        let mut stmt = conn.prepare(
            "SELECT id FROM changes
             WHERE group_id = ?1 AND undone_by IS NULL AND action <> 'change.undo'
             ORDER BY id",
        )?;
        let ids = stmt
            .query_map([group], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<i64>>>()?;
        Ok(ids)
    };

    match target {
        UndoTarget::Group(g) => pending_in_group(g),
        UndoTarget::Change(id) => {
            let row: Option<(Option<i64>, String)> = conn
                .query_row(
                    "SELECT undone_by, action FROM changes WHERE id = ?1",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            match row {
                None => Err(Error::not_found("change", id)),
                Some((Some(_), _)) => Err(Error::invalid(format!("change {id} is already undone"))),
                Some((None, a)) if a == "change.undo" => {
                    Err(Error::invalid("an undo cannot itself be undone yet"))
                }
                Some((None, _)) => Ok(vec![*id]),
            }
        }
        UndoTarget::Last => {
            let last: Option<(i64, Option<String>)> = conn
                .query_row(
                    "SELECT id, group_id FROM changes
                     WHERE undone_by IS NULL AND action <> 'change.undo'
                     ORDER BY id DESC LIMIT 1",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            match last {
                None => Ok(vec![]),
                Some((_, Some(g))) => pending_in_group(&g),
                Some((id, None)) => Ok(vec![id]),
            }
        }
    }
}

// ---- loading -------------------------------------------------------------

fn uncategorized_id(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT id FROM accounts WHERE system_key = 'uncategorized'",
        [],
        |r| r.get(0),
    )?)
}

fn load_account(conn: &Connection, id: i64) -> Result<Account> {
    let row = conn
        .query_row(
            "SELECT id, name, kind, parent_id, archived, system_key FROM accounts WHERE id = ?1",
            [id],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<i64>>(3)?,
                    r.get::<_, bool>(4)?,
                    r.get::<_, Option<String>>(5)?,
                ))
            },
        )
        .optional()?
        .ok_or_else(|| Error::not_found("account", id))?;
    Ok(Account {
        id: row.0,
        name: row.1,
        kind: AccountKind::parse(&row.2)?,
        parent_id: row.3,
        archived: row.4,
        system_key: row.5,
    })
}

fn load_transaction(conn: &Connection, id: i64) -> Result<Transaction> {
    let (date, payee, memo, import_row_id) = conn
        .query_row(
            "SELECT date, payee, memo, import_row_id FROM transactions WHERE id = ?1",
            [id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, Option<i64>>(3)?,
                ))
            },
        )
        .optional()?
        .ok_or_else(|| Error::not_found("transaction", id))?;
    let date = NaiveDate::parse_from_str(&date, "%Y-%m-%d")
        .map_err(|e| Error::invalid(format!("bad stored date '{date}': {e}")))?;
    let mut stmt = conn.prepare(
        "SELECT account_id, amount_cents, memo, cleared FROM postings
         WHERE transaction_id = ?1 ORDER BY id",
    )?;
    let postings = stmt
        .query_map([id], |r| {
            Ok(Posting {
                account_id: r.get(0)?,
                amount_cents: r.get(1)?,
                memo: r.get(2)?,
                cleared: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Transaction {
        id,
        date,
        payee,
        memo,
        import_row_id,
        postings,
    })
}
