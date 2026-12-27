use std::cell::RefCell;
use std::path::{Path, PathBuf};

use chrono::{NaiveDate, Utc};
use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, ErrorCode, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::actions::{Action, Body, Event, ImportRow, TxnInput};
use crate::error::{Error, Result};
use crate::leftover;
use crate::model::{Account, AccountKind, Posting, Transaction, check_currency};
use crate::schema;

/// Who is making a change and how.
#[derive(Clone, Debug)]
pub struct Ctx {
    /// `user`, `agent` or `plugin:<id>`.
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
    /// What happened, for plugins to react to. Empty for a dry run.
    pub events: Vec<Event>,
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
    DeleteAccount {
        id: i64,
    },
    RestoreAccount {
        account: Account,
    },
    DeleteTransaction {
        id: i64,
    },
    RestoreTransaction {
        transaction: Transaction,
    },
    DeleteImportBatch {
        batch_id: i64,
    },
    RestoreBookCurrency {
        currency: String,
        accounts: Vec<i64>,
    },
    RestorePrice {
        date: String,
        currency: String,
        rate: Option<f64>,
    },
    RestorePluginData {
        plugin_id: String,
        collection: String,
        key: String,
        value: Option<Value>,
    },
}

pub struct Book {
    conn: Connection,
    /// The path it was opened by, made absolute, and the file that led to.
    /// The path is not SQLite's own, which has symbolic links resolved and so
    /// misses that a link was replaced. `None` when the path names no file,
    /// as for a book in memory.
    file: Option<(PathBuf, FileId)>,
    /// How many units of work are open, one inside the other.
    units: usize,
    /// The file as it was when the outermost unit began.
    before: Option<Stamp>,
    /// Why the outermost unit can't be saved any more.
    failed: RefCell<Option<String>>,
}

/// Which file a path leads to, to notice that another took its place.
#[cfg(unix)]
type FileId = (u64, u64);
/// Windows keeps a file that a program has open, so this only checks that it is
/// there. A move then leaves the old file behind, and changes to it are still
/// accepted but don't reach the moved book.
#[cfg(not(unix))]
type FileId = ();

fn file_id(path: &Path) -> std::io::Result<FileId> {
    let meta = std::fs::metadata(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok((meta.dev(), meta.ino()))
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        Ok(())
    }
}

/// What changes when another program writes into a file: its size and the time
/// it was last written.
#[cfg(unix)]
type Stamp = (u64, i64, i64);
/// Windows can report the time of an earlier write late, so this sees nothing.
#[cfg(not(unix))]
type Stamp = ();

fn stamp(path: &Path) -> std::io::Result<Stamp> {
    let meta = std::fs::metadata(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok((meta.len(), meta.mtime(), meta.mtime_nsec()))
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        Ok(())
    }
}

/// Whether the disk or the memory failed, and not what was asked.
fn storage_failed(e: &Error) -> bool {
    matches!(e, Error::Sqlite(e) if matches!(
        e.sqlite_error_code(),
        Some(
            ErrorCode::DiskFull
                | ErrorCode::SystemIoFailure
                | ErrorCode::OutOfMemory
                | ErrorCode::CannotOpen
                | ErrorCode::DatabaseCorrupt
        )
    ))
}

impl Book {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        leftover::settle(path)?;
        let conn = Connection::open(path)?;
        leftover::leave_wal(&conn)?;
        let mut book = Self::init(conn)?;
        let path =
            std::path::absolute(path).map_err(|e| Error::Io(format!("{}: {e}", path.display())))?;
        book.file = file_id(&path).ok().map(|id| (path, id));
        Ok(book)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    pub(crate) fn conn(&self) -> &Connection {
        &self.conn
    }

    /// Lower SQLite's limit on how far one query may expand views and
    /// subqueries (1000 by default; SQLite counts every mention of a view
    /// again, so views built on views add up fast). Tests use it to check the
    /// default plugins' queries leave room for plugins built on top of them.
    #[doc(hidden)]
    pub fn set_expansion_limit(&self, limit: i32) -> Result<()> {
        self.conn
            .set_limit(rusqlite::limits::Limit::SQLITE_LIMIT_EXPR_DEPTH, limit)?;
        Ok(())
    }

    fn init(mut conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "foreign_keys", true)?;
        // Write nothing to the book's file before a commit, however much one
        // changes: until then others can read the book, and `end_unit` can tell
        // that another program wrote to the file.
        conn.pragma_update(None, "cache_spill", false)?;
        schema::migrate(&mut conn)?;
        Ok(Book {
            conn,
            file: None,
            units: 0,
            before: None,
            failed: RefCell::new(None),
        })
    }

    /// Refuse a change once the book's file was moved, replaced or deleted.
    /// SQLite would go on writing to the old file, and the change would be
    /// lost when this book closes.
    pub(crate) fn check_file(&self) -> Result<()> {
        let Some((path, opened)) = &self.file else {
            return Ok(());
        };
        match file_id(path) {
            // Another copy may have been written into the same file. SQLite
            // notices by its count of changes, which can be the same in two
            // copies, and would then write back the pages it remembers. Have
            // it forget them, so the change is made to what is there now.
            Ok(now) if now == *opened => Ok(self.conn.execute_batch("PRAGMA shrink_memory")?),
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(Error::Io(format!("{}: {e}", path.display())))
            }
            _ => Err(Error::BookGone(path.display().to_string())),
        }
    }

    // ---- actions -------------------------------------------------------

    pub fn apply(&mut self, ctx: &Ctx, action: Action) -> Result<Applied> {
        let out = self.all_or_nothing(!ctx.dry_run, |book| {
            let mut events = Vec::new();
            let (result, inverse) = exec(&book.conn, &action, &mut events)?;
            let change_id = log_change(
                &book.conn,
                ctx,
                action.name(),
                &serde_json::to_value(&action)?,
                &inverse,
            )?;
            Ok(if ctx.dry_run {
                Applied {
                    change_id: None,
                    dry_run: true,
                    result,
                    events: Vec::new(),
                }
            } else {
                Applied {
                    change_id: Some(change_id),
                    dry_run: false,
                    result,
                    events,
                }
            })
        });
        self.noting(out)
    }

    /// Write a consistent copy of the book to `path` (which must not exist).
    pub fn copy_to(&self, path: &Path) -> Result<()> {
        let path = path
            .to_str()
            .ok_or_else(|| Error::invalid("copy path is not valid UTF-8"))?;
        self.conn.execute("VACUUM INTO ?1", [path])?;
        Ok(())
    }

    /// Start a unit of work that `end_unit` keeps or rolls back as a whole,
    /// for work done step by step from outside, such as an import with what
    /// plugins do in reaction. Units can be inside one another, and only the end
    /// of the outermost one saves.
    ///
    /// The outermost one first waits a few seconds for another program that is
    /// saving, and until it ends others can read the book but not change it.
    pub fn begin_unit(&mut self) -> Result<()> {
        if self.units > 0 {
            self.check_unit()?;
            self.conn.execute_batch("SAVEPOINT nestegg_unit")?;
        } else {
            self.check_file()?;
            // Immediate: SQLite waits for another program that is saving only
            // when the first thing asked for is to write.
            self.conn.execute_batch("BEGIN IMMEDIATE")?;
            self.failed.replace(None);
            self.before = self.file.as_ref().and_then(|(path, _)| stamp(path).ok());
        }
        self.units += 1;
        Ok(())
    }

    /// Keep everything since `begin_unit`, or roll it all back. When keeping
    /// fails, it is all rolled back too.
    pub fn end_unit(&mut self, keep: bool) -> Result<()> {
        self.units = self
            .units
            .checked_sub(1)
            .ok_or_else(|| Error::invalid("no unit of work is open"))?;
        if self.units > 0 {
            if keep {
                self.check_unit()?;
                self.conn.execute_batch("RELEASE nestegg_unit")?;
            } else if !self.conn.is_autocommit() {
                self.conn
                    .execute_batch("ROLLBACK TO nestegg_unit; RELEASE nestegg_unit")?;
            }
            return Ok(());
        }
        let saved = if keep { self.save() } else { Ok(()) };
        // Also after a failed commit, which can leave the work waiting for
        // another try. Later changes would then join it and not be saved.
        if !self.conn.is_autocommit() {
            self.conn.execute_batch("ROLLBACK")?;
        }
        saved
    }

    /// Commit the outermost unit, unless part of it is missing or the book is
    /// no longer the one it was made to.
    fn save(&self) -> Result<()> {
        self.check_unit()?;
        self.check_file()?;
        if let Some((path, _)) = &self.file
            && stamp(path).ok() != self.before
            && !self.uses_log()?
        {
            return Err(Error::Io(format!(
                "another program, such as a sync tool, wrote to {} while this was being saved, so \
                 nothing of it was saved; check the book and try again",
                path.display()
            )));
        }
        Ok(self.conn.execute_batch("COMMIT")?)
    }

    /// Whether an older Nestegg has the book open, which can then write saved
    /// changes from its log into the file at any time.
    fn uses_log(&self) -> Result<bool> {
        let mode: String = self
            .conn
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))?;
        Ok(mode == "wal")
    }

    /// Fail once a part of the open unit is lost, whoever was told about it: a
    /// plugin may have ignored the error. After some failures SQLite has rolled
    /// back the whole unit, and would save what comes next on its own.
    fn check_unit(&self) -> Result<()> {
        if let Some(why) = &*self.failed.borrow() {
            return Err(Error::Io(format!(
                "the book could not be read or written, so nothing of this was saved: {why}"
            )));
        }
        Ok(())
    }

    /// Note a failure of the disk in the open unit.
    fn noting<T>(&self, out: Result<T>) -> Result<T> {
        if let Err(e) = &out
            && self.units > 0
            && (storage_failed(e) || self.conn.is_autocommit())
        {
            self.failed.borrow_mut().get_or_insert(e.to_string());
        }
        out
    }

    /// Run `f` as one unit: if it fails, or `keep` is false (a dry run),
    /// everything it changed is rolled back.
    pub fn all_or_nothing<T, E: From<Error>>(
        &mut self,
        keep: bool,
        f: impl FnOnce(&mut Self) -> std::result::Result<T, E>,
    ) -> std::result::Result<T, E> {
        self.begin_unit()?;
        let out = f(self);
        let ended = self.end_unit(keep && out.is_ok());
        let out = out?;
        ended?;
        Ok(out)
    }

    /// Reverse changes. Returns the ids of the changes undone.
    ///
    /// Undo restores the state recorded at the time of each change, so undoing
    /// an older change after later edits to the same record overwrites them.
    pub fn undo(&mut self, ctx: &Ctx, target: UndoTarget) -> Result<Vec<i64>> {
        let out = self.all_or_nothing(true, |book| undo(&book.conn, ctx, &target));
        self.noting(out)
    }

    // ---- reads ---------------------------------------------------------

    /// Changes whenever another connection commits to the book. Poll it to
    /// notice changes made by other processes (the CLI, an agent).
    pub fn data_version(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("PRAGMA data_version", [], |r| r.get(0))?)
    }

    pub fn account(&self, id: i64) -> Result<Account> {
        load_account(&self.conn, id)
    }

    /// The book's currency, e.g. "CAD".
    pub fn currency(&self) -> Result<String> {
        book_currency(&self.conn)
    }

    /// True for a new book whose currency nobody has chosen yet: no
    /// transactions, and no `book.set_currency`. The app asks on first run.
    pub fn needs_currency(&self) -> Result<bool> {
        Ok(self.conn.query_row(
            "SELECT NOT EXISTS (SELECT 1 FROM transactions)
                AND (SELECT value FROM book_settings WHERE key = 'currency_chosen') = '0'",
            [],
            |r| r.get(0),
        )?)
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
        self.noting(self.run_query(sql))
    }

    fn run_query(&self, sql: &str) -> Result<QueryResult> {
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

impl Book {
    /// Like [`Book::query`], but only data reached through a view may be read:
    /// the core `v_*` views and views published by plugins. Raw tables are
    /// refused. Used for queries from plugins.
    pub fn query_views_only(&mut self, sql: &str) -> Result<QueryResult> {
        let views: std::collections::HashSet<String> = {
            let mut stmt = self
                .conn
                .prepare("SELECT name FROM sqlite_master WHERE type = 'view'")?;
            stmt.query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?
        };
        self.conn
            .authorizer(Some(move |ctx: AuthContext<'_>| match ctx.action {
                AuthAction::Select | AuthAction::Function { .. } | AuthAction::Recursive => {
                    Authorization::Allow
                }
                // Top-level reads must name a view; reads inside a view are fine.
                // An empty column is SQLite counting rows (COUNT(*) through a
                // flattened view): it exposes a row count only.
                AuthAction::Read {
                    table_name,
                    column_name,
                } if ctx.accessor.is_some()
                    || views.contains(table_name)
                    || column_name.is_empty() =>
                {
                    Authorization::Allow
                }
                _ => Authorization::Deny,
            }))?;
        let result = self.query(sql);
        self.conn
            .authorizer(None::<fn(AuthContext<'_>) -> Authorization>)?;
        result.map_err(|e| match e {
            Error::Sqlite(rusqlite::Error::SqliteFailure(f, _))
                if f.code == rusqlite::ErrorCode::AuthorizationForStatementDenied =>
            {
                Error::invalid("plugins may only read v_* views and published plugin views")
            }
            other => other,
        })
    }

    /// Create or replace a view published by a plugin. `select` must be one
    /// SELECT statement.
    pub fn publish_view(&mut self, name: &str, select: &str) -> Result<()> {
        let ok = !name.is_empty()
            && !name.starts_with("v_")
            && name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
        if !ok {
            return Err(Error::invalid(format!(
                "view name '{name}' must be lowercase letters, digits and _, and not start with v_"
            )));
        }
        let select = select.trim().trim_end_matches(';');
        // Leading "-- comment" lines are fine; the statement must be a SELECT.
        let first = select
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with("--"))
            .unwrap_or("");
        if !first.to_ascii_lowercase().starts_with("select") {
            return Err(Error::invalid(format!("view '{name}' must be a SELECT")));
        }
        let create = format!("CREATE VIEW {name} AS {select}");
        let existing: Option<(String, Option<String>)> = self
            .conn
            .query_row(
                "SELECT type, sql FROM sqlite_master WHERE name = ?1",
                [name],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        match existing {
            None => {}
            // Unchanged: skip the write so other processes don't see a change.
            Some((kind, Some(sql))) if kind == "view" && sql == create => return Ok(()),
            Some((kind, _)) if kind == "view" => {}
            Some((other, _)) => {
                return Err(Error::invalid(format!("'{name}' is already a {other}")));
            }
        }
        let tx = self.conn.savepoint()?;
        tx.execute(&format!("DROP VIEW IF EXISTS {name}"), [])?;
        tx.execute(&create, [])?;
        tx.commit()?;
        Ok(())
    }

    /// Names of views that are not core `v_*` views, i.e. published by plugins
    /// or built by the plugin host.
    pub fn published_views(&self) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT name FROM sqlite_master WHERE type = 'view' AND name NOT LIKE 'v\\_%' ESCAPE '\\' ORDER BY name",
        )?;
        let names = stmt
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        Ok(names)
    }

    /// Drop a published view. Core `v_*` views cannot be dropped.
    pub fn drop_view(&mut self, name: &str) -> Result<()> {
        if !self.published_views()?.iter().any(|v| v == name) {
            return Err(Error::not_found("published view", name));
        }
        self.conn.execute(&format!("DROP VIEW {name}"), [])?;
        Ok(())
    }

    /// Column names a view or query returns.
    pub fn columns_of(&self, view: &str) -> Result<Vec<String>> {
        let stmt = self
            .conn
            .prepare(&format!("SELECT * FROM {view} LIMIT 0"))?;
        Ok(stmt.column_names().map(|c| c.to_string()).collect())
    }

    pub fn plugin_data_get(
        &self,
        plugin_id: &str,
        collection: &str,
        key: &str,
    ) -> Result<Option<Value>> {
        self.noting(plugin_data_get(&self.conn, plugin_id, collection, key))
    }

    /// Whether a plugin has stored any documents of its own (collections
    /// starting with `_` are Nestegg's notes about the plugin).
    pub fn plugin_has_data(&self, plugin_id: &str) -> Result<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM plugin_data WHERE plugin_id = ?1 AND substr(collection, 1, 1) <> '_')",
            [plugin_id],
            |r| r.get(0),
        )?)
    }

    /// All documents in a plugin's collection as (key, value), ordered by key.
    pub fn plugin_data_list(
        &self,
        plugin_id: &str,
        collection: &str,
    ) -> Result<Vec<(String, Value)>> {
        self.noting(self.list_plugin_data(plugin_id, collection))
    }

    fn list_plugin_data(&self, plugin_id: &str, collection: &str) -> Result<Vec<(String, Value)>> {
        let mut stmt = self.conn.prepare(
            "SELECT key, value_json FROM plugin_data WHERE plugin_id = ?1 AND collection = ?2 ORDER BY key",
        )?;
        let rows = stmt
            .query_map(params![plugin_id, collection], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter()
            .map(|(k, v)| Ok((k, serde_json::from_str(&v)?)))
            .collect()
    }
}

// ---- action execution ----------------------------------------------------

fn exec(
    conn: &Connection,
    action: &Action,
    events: &mut Vec<Event>,
) -> Result<(Value, Vec<Inverse>)> {
    match action {
        Action::AccountCreate {
            name,
            kind,
            parent_id,
            currency,
        } => {
            let name = clean_name(name)?;
            if let Some(p) = parent_id {
                load_account(conn, *p)?;
            }
            let currency = match currency {
                Some(c) => check_currency(c)?,
                None => book_currency(conn)?,
            };
            conn.execute(
                "INSERT INTO accounts (name, kind, parent_id, currency) VALUES (?1, ?2, ?3, ?4)",
                params![name, kind.as_str(), parent_id, currency],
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
                    return Err(Error::invalid("an account cannot be its own parent"));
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
            events.push(changed(id, "created"));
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
            events.push(changed(update.id, "updated"));
            Ok((
                json!({ "id": update.id, "postings": postings }),
                vec![Inverse::RestoreTransaction {
                    transaction: before,
                }],
            ))
        }
        Action::TransactionDelete { id } => {
            let before = load_transaction(conn, *id)?;
            conn.execute("DELETE FROM transactions WHERE id = ?1", [id])?;
            events.push(changed(*id, "deleted"));
            Ok((
                json!({ "id": id }),
                vec![Inverse::RestoreTransaction {
                    transaction: before,
                }],
            ))
        }
        Action::TransactionSetCategory { id, category_id } => {
            let before = load_transaction(conn, *id)?;
            let category = load_account(conn, *category_id)?;
            if category.archived {
                return Err(Error::invalid(format!(
                    "account '{}' is archived",
                    category.name
                )));
            }
            // The category side is every posting not on an asset/liability account.
            let mut category_postings = Vec::new();
            for (i, p) in before.postings.iter().enumerate() {
                let a = load_account(conn, p.account_id)?;
                if !matches!(a.kind, AccountKind::Asset | AccountKind::Liability) {
                    category_postings.push(i);
                }
            }
            let [i] = category_postings[..] else {
                return Err(Error::invalid(format!(
                    "transaction {id} has {} category postings; use transaction.update for splits and transfers",
                    category_postings.len()
                )));
            };
            let mut postings = before.postings.clone();
            let old = load_account(conn, postings[i].account_id)?;
            if old.currency != category.currency {
                // Same worth in the book's currency, in the new account's currency.
                let value = postings[i].value_cents.unwrap_or(postings[i].amount_cents);
                if category.currency == book_currency(conn)? {
                    postings[i].amount_cents = value;
                    postings[i].value_cents = None;
                } else {
                    let rate = rate_for(conn, &category.currency, before.date)?;
                    postings[i].amount_cents = rate.amount_for(value);
                    postings[i].value_cents = Some(value);
                }
            }
            postings[i].account_id = *category_id;
            conn.execute("DELETE FROM postings WHERE transaction_id = ?1", [id])?;
            insert_postings(conn, *id, &postings)?;
            events.push(changed(*id, "updated"));
            Ok((
                json!({ "id": id, "category_id": category_id }),
                vec![Inverse::RestoreTransaction {
                    transaction: before,
                }],
            ))
        }
        Action::TransactionMatchTransfer { id, other_id } => {
            match_transfer(conn, *id, *other_id, events)
        }
        Action::ImportRows {
            account_id,
            file_name,
            parser,
            rows,
        } => import_rows(conn, *account_id, file_name, parser, rows, events),
        Action::BookSetCurrency { currency } => {
            let new = check_currency(currency)?;
            let count: i64 =
                conn.query_row("SELECT COUNT(*) FROM transactions", [], |r| r.get(0))?;
            if count > 0 {
                return Err(Error::invalid(
                    "the book's currency can only be set while it has no transactions",
                ));
            }
            let old = book_currency(conn)?;
            let mut stmt = conn.prepare("SELECT id FROM accounts WHERE currency = ?1")?;
            let accounts = stmt
                .query_map([&old], |r| r.get(0))?
                .collect::<rusqlite::Result<Vec<i64>>>()?;
            conn.execute(
                "UPDATE accounts SET currency = ?1 WHERE currency = ?2",
                params![new, old],
            )?;
            conn.execute(
                "UPDATE book_settings SET value = ?1 WHERE key = 'currency'",
                [&new],
            )?;
            // Choosing stays chosen, even after an undo: the prompt is for new books.
            conn.execute(
                "UPDATE book_settings SET value = '1' WHERE key = 'currency_chosen'",
                [],
            )?;
            Ok((
                json!({ "currency": new }),
                vec![Inverse::RestoreBookCurrency {
                    currency: old,
                    accounts,
                }],
            ))
        }
        Action::PriceSet {
            date,
            currency,
            rate,
        } => {
            let currency = check_currency(currency)?;
            if currency == book_currency(conn)? {
                return Err(Error::invalid(format!(
                    "{currency} is the book's currency; its rate is always 1"
                )));
            }
            if !(rate.is_finite() && *rate > 0.0) {
                return Err(Error::invalid(format!(
                    "rate must be a positive number, got {rate}"
                )));
            }
            let date = date.to_string();
            let before = price_get(conn, &date, &currency)?;
            conn.execute(
                "INSERT INTO prices (date, currency, rate) VALUES (?1, ?2, ?3)
                 ON CONFLICT (currency, date) DO UPDATE SET rate = excluded.rate",
                params![date, currency, rate],
            )?;
            Ok((
                json!({ "date": date, "currency": currency, "rate": rate }),
                vec![Inverse::RestorePrice {
                    date,
                    currency,
                    rate: before,
                }],
            ))
        }
        Action::PriceDelete { date, currency } => {
            let currency = check_currency(currency)?;
            let date = date.to_string();
            let before = price_get(conn, &date, &currency)?
                .ok_or_else(|| Error::not_found("price", format!("{currency} on {date}")))?;
            conn.execute(
                "DELETE FROM prices WHERE date = ?1 AND currency = ?2",
                params![date, currency],
            )?;
            Ok((
                json!({ "date": date, "currency": currency }),
                vec![Inverse::RestorePrice {
                    date,
                    currency,
                    rate: Some(before),
                }],
            ))
        }
        Action::PluginDataPut {
            plugin_id,
            collection,
            key,
            value,
        } => {
            let before = plugin_data_get(conn, plugin_id, collection, key)?;
            conn.execute(
                "INSERT INTO plugin_data (plugin_id, collection, key, value_json, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (plugin_id, collection, key)
                 DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
                params![
                    plugin_id,
                    collection,
                    key,
                    value.to_string(),
                    Utc::now().to_rfc3339()
                ],
            )?;
            Ok((
                Value::Null,
                vec![Inverse::RestorePluginData {
                    plugin_id: plugin_id.clone(),
                    collection: collection.clone(),
                    key: key.clone(),
                    value: before,
                }],
            ))
        }
        Action::PluginDataDelete {
            plugin_id,
            collection,
            key,
        } => {
            let before = plugin_data_get(conn, plugin_id, collection, key)?;
            conn.execute(
                "DELETE FROM plugin_data WHERE plugin_id = ?1 AND collection = ?2 AND key = ?3",
                params![plugin_id, collection, key],
            )?;
            Ok((
                Value::Null,
                vec![Inverse::RestorePluginData {
                    plugin_id: plugin_id.clone(),
                    collection: collection.clone(),
                    key: key.clone(),
                    value: before,
                }],
            ))
        }
    }
}

fn changed(id: i64, kind: &str) -> Event {
    Event {
        name: "transaction.changed".into(),
        payload: json!({ "transaction_id": id, "kind": kind }),
    }
}

/// Stable identity for a bank row, used to skip rows imported before.
/// The bank's id when there is one; otherwise date, amount, normalized payee
/// and how many identical rows came before it in the same file.
fn fingerprint(row: &ImportRow, seq: usize) -> String {
    match &row.bank_id {
        Some(id) if !id.trim().is_empty() => format!("id:{}", id.trim()),
        _ => {
            let payee: String = row
                .payee
                .to_uppercase()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            format!("{}|{}|{}|{}", row.date, row.amount_cents, payee, seq)
        }
    }
}

/// Indexes of a transaction's postings on asset or liability accounts, and of
/// the rest (its category side).
fn sides(conn: &Connection, t: &Transaction) -> Result<(Vec<usize>, Vec<usize>)> {
    let (mut own, mut cat) = (Vec::new(), Vec::new());
    for (i, p) in t.postings.iter().enumerate() {
        if matches!(
            load_account(conn, p.account_id)?.kind,
            AccountKind::Asset | AccountKind::Liability
        ) {
            own.push(i);
        } else {
            cat.push(i);
        }
    }
    Ok((own, cat))
}

fn match_transfer(
    conn: &Connection,
    id: i64,
    other_id: i64,
    events: &mut Vec<Event>,
) -> Result<(Value, Vec<Inverse>)> {
    if id == other_id {
        return Err(Error::invalid("id and other_id are the same transaction"));
    }
    let a = load_transaction(conn, id)?;
    let b = load_transaction(conn, other_id)?;
    let unc = uncategorized_id(conn)?;
    let (b_own, b_cat) = sides(conn, &b)?;
    let [bi] = b_own[..] else {
        return Err(Error::invalid(format!(
            "transaction {other_id} isn't a single entry in one account"
        )));
    };
    if b_cat.iter().any(|&i| b.postings[i].account_id != unc) {
        return Err(Error::invalid(format!(
            "transaction {other_id} already has a category; only an uncategorized entry can be merged into a transfer"
        )));
    }
    let pb = &b.postings[bi];
    let (a_own, a_cat) = sides(conn, &a)?;
    let uncategorized_entry =
        a_own.len() == 1 && a_cat.iter().all(|&i| a.postings[i].account_id == unc);
    let postings = if uncategorized_entry {
        let pa = &a.postings[a_own[0]];
        if pa.account_id == pb.account_id {
            return Err(Error::invalid(
                "both entries are in the same account; a transfer is between two accounts",
            ));
        }
        if pa.amount_cents.signum() == pb.amount_cents.signum() {
            return Err(Error::invalid(
                "both entries move money the same way; a transfer goes out of one account and into the other",
            ));
        }
        let (xa, xb) = (
            load_account(conn, pa.account_id)?,
            load_account(conn, pb.account_id)?,
        );
        let book = book_currency(conn)?;
        let (mut pa2, mut pb2) = (pa.clone(), pb.clone());
        if xa.currency == xb.currency {
            if pa.amount_cents != -pb.amount_cents {
                return Err(Error::invalid(format!(
                    "the amounts differ ({} and {}); a transfer in one currency moves the same amount",
                    pa.amount_cents, pb.amount_cents
                )));
            }
            pb2.value_cents = pa.value_cents.map(|v| -v);
        } else if xa.currency == book {
            // What actually arrived sets the rate.
            pb2.value_cents = Some(-pa.amount_cents);
        } else if xb.currency == book {
            pa2.value_cents = Some(-pb.amount_cents);
        } else {
            pb2.value_cents = Some(-pa.value_cents.unwrap_or(pa.amount_cents));
        }
        Some(vec![pa2, pb2])
    } else if a_own.len() == 2 && a_cat.is_empty() {
        // Already a transfer: b must be a copy of its side in b's account.
        let Some(&dup) = a_own
            .iter()
            .find(|&&i| a.postings[i].account_id == pb.account_id)
        else {
            return Err(Error::invalid(format!(
                "transaction {id} is a transfer between two other accounts"
            )));
        };
        if a.postings[dup].amount_cents != pb.amount_cents {
            return Err(Error::invalid(format!(
                "transaction {id} moves {} in that account, not {}",
                a.postings[dup].amount_cents, pb.amount_cents
            )));
        }
        None
    } else {
        return Err(Error::invalid(format!(
            "transaction {id} must be an uncategorized entry in one account, or a transfer"
        )));
    };

    if let Some(postings) = &postings {
        conn.execute("DELETE FROM postings WHERE transaction_id = ?1", [id])?;
        insert_postings(conn, id, postings)?;
        events.push(changed(id, "updated"));
    }
    conn.execute("DELETE FROM transactions WHERE id = ?1", [other_id])?;
    if let Some(row) = b.import_row_id {
        // Its bank row now stands for the transfer, so it's never re-imported.
        conn.execute(
            "UPDATE import_rows SET transaction_id = ?1 WHERE id = ?2",
            params![id, row],
        )?;
    }
    events.push(changed(other_id, "deleted"));
    Ok((
        json!({ "id": id, "removed": other_id, "merged": postings.is_some() }),
        vec![
            Inverse::RestoreTransaction { transaction: a },
            Inverse::RestoreTransaction { transaction: b },
        ],
    ))
}

fn import_rows(
    conn: &Connection,
    account_id: i64,
    file_name: &str,
    parser: &str,
    rows: &[ImportRow],
    events: &mut Vec<Event>,
) -> Result<(Value, Vec<Inverse>)> {
    let account = load_account(conn, account_id)?;
    if !matches!(account.kind, AccountKind::Asset | AccountKind::Liability) {
        return Err(Error::invalid(format!(
            "imports go into an asset or liability account; '{}' is {}",
            account.name,
            account.kind.as_str()
        )));
    }
    if account.archived {
        return Err(Error::invalid(format!(
            "account '{}' is archived",
            account.name
        )));
    }
    conn.execute(
        "INSERT INTO import_batches (account_id, file_name, parser, imported_at) VALUES (?1, ?2, ?3, ?4)",
        params![account_id, file_name, parser, Utc::now().to_rfc3339()],
    )?;
    let batch_id = conn.last_insert_rowid();
    let uncategorized = uncategorized_id(conn)?;
    let foreign = account.currency != book_currency(conn)?;

    let mut seen: std::collections::HashMap<String, usize> = Default::default();
    let mut created = Vec::new();
    let mut skipped = 0usize;
    for row in rows {
        if row.amount_cents == 0 {
            skipped += 1;
            continue;
        }
        let base = fingerprint(row, 0);
        let seq = {
            let n = seen.entry(base).or_insert(0);
            *n += 1;
            *n
        };
        let fp = fingerprint(row, seq);
        let exists: bool = conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM import_rows WHERE account_id = ?1 AND fingerprint = ?2)",
            params![account_id, fp],
            |r| r.get(0),
        )?;
        if exists {
            skipped += 1;
            continue;
        }
        conn.execute(
            "INSERT INTO import_rows (batch_id, account_id, raw_json, fingerprint) VALUES (?1, ?2, ?3, ?4)",
            params![batch_id, account_id, serde_json::to_string(row)?, fp],
        )?;
        let row_id = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO transactions (date, payee, memo, import_row_id) VALUES (?1, ?2, ?3, ?4)",
            params![row.date.to_string(), row.payee.trim(), row.memo, row_id],
        )?;
        let txn_id = conn.last_insert_rowid();
        // A row in another currency is worth its amount at that day's rate.
        let value = if foreign {
            let rate = rate_for(conn, &account.currency, row.date)?;
            Some(rate.value_of(row.amount_cents))
        } else {
            None
        };
        insert_postings(
            conn,
            txn_id,
            &[
                Posting {
                    account_id,
                    amount_cents: row.amount_cents,
                    value_cents: value,
                    memo: None,
                    cleared: false,
                },
                Posting {
                    account_id: uncategorized,
                    amount_cents: -value.unwrap_or(row.amount_cents),
                    value_cents: None,
                    memo: None,
                    cleared: false,
                },
            ],
        )?;
        conn.execute(
            "UPDATE import_rows SET transaction_id = ?1 WHERE id = ?2",
            params![txn_id, row_id],
        )?;
        created.push(txn_id);
    }

    if !created.is_empty() {
        events.push(Event {
            name: "transaction.imported".into(),
            payload: json!({ "transaction_ids": created, "account_id": account_id, "batch_id": batch_id }),
        });
    }
    events.push(Event {
        name: "import.completed".into(),
        payload: json!({ "batch_id": batch_id, "account_id": account_id,
                         "created": created.len(), "skipped": skipped }),
    });
    Ok((
        json!({ "batch_id": batch_id, "created": created, "skipped": skipped }),
        vec![Inverse::DeleteImportBatch { batch_id }],
    ))
}

fn plugin_data_get(
    conn: &Connection,
    plugin_id: &str,
    collection: &str,
    key: &str,
) -> Result<Option<Value>> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT value_json FROM plugin_data WHERE plugin_id = ?1 AND collection = ?2 AND key = ?3",
            params![plugin_id, collection, key],
            |r| r.get(0),
        )
        .optional()?;
    Ok(match raw {
        Some(s) => Some(serde_json::from_str(&s)?),
        None => None,
    })
}

fn clean_name(name: &str) -> Result<String> {
    let n = name.trim();
    if n.is_empty() {
        return Err(Error::invalid("account name cannot be empty"));
    }
    Ok(n.to_string())
}

/// Turn either input form into postings and check the ledger rules: values
/// (amounts in the book's currency) sum to zero. A posting in another
/// currency without a value gets one: the balancing figure when it's the only
/// one missing, otherwise its amount at the nearest known rate.
fn resolve_postings(conn: &Connection, input: &TxnInput) -> Result<Vec<Posting>> {
    let mut postings = match input.body()? {
        Body::Postings(p) => p.to_vec(),
        Body::Simple {
            account_id,
            amount_cents,
            category_id,
            category_amount_cents,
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
            let other = load_account(conn, category)?;
            let other_amount = match category_amount_cents {
                Some(c) if other.currency == account.currency && c != -amount_cents => {
                    return Err(Error::invalid(
                        "category_amount_cents is for transfers between currencies; both accounts are in the same one",
                    ));
                }
                Some(c) => c,
                None if other.currency != account.currency
                    && other.currency != book_currency(conn)?
                    && account.currency != book_currency(conn)? =>
                {
                    return Err(Error::invalid(format!(
                        "'{}' is in {} and '{}' in {}; give category_amount_cents",
                        account.name, account.currency, other.name, other.currency
                    )));
                }
                None if other.currency != account.currency => {
                    // One side is in the book's currency: the other side's
                    // amount follows from the rate.
                    let book = book_currency(conn)?;
                    let (foreign, cents) = if account.currency == book {
                        (&other.currency, -amount_cents)
                    } else {
                        (&account.currency, -amount_cents)
                    };
                    let rate = rate_for(conn, foreign, input.date)?;
                    if account.currency == book {
                        rate.amount_for(cents)
                    } else {
                        rate.value_of(cents)
                    }
                }
                None => -amount_cents,
            };
            vec![
                Posting {
                    account_id,
                    amount_cents,
                    value_cents: None,
                    memo: None,
                    cleared: false,
                },
                Posting {
                    account_id: category,
                    amount_cents: other_amount,
                    value_cents: None,
                    memo: None,
                    cleared: false,
                },
            ]
        }
    };

    if postings.len() < 2 {
        return Err(Error::invalid("a transaction needs at least two postings"));
    }
    let book = book_currency(conn)?;
    let mut missing = Vec::new();
    for (i, p) in postings.iter_mut().enumerate() {
        let a = load_account(conn, p.account_id)?;
        if a.archived {
            return Err(Error::invalid(format!("account '{}' is archived", a.name)));
        }
        if a.currency == book {
            match p.value_cents {
                Some(v) if v != p.amount_cents => {
                    return Err(Error::invalid(format!(
                        "'{}' is in the book's currency ({book}), so its value is its amount; leave value_cents out",
                        a.name
                    )));
                }
                _ => p.value_cents = None,
            }
        } else if let Some(v) = p.value_cents {
            check_value(&a, p.amount_cents, v)?;
        } else {
            missing.push((i, a));
        }
    }
    let value = |p: &Posting| p.value_cents.unwrap_or(p.amount_cents) as i128;
    match missing.len() {
        0 => {}
        1 => {
            let (i, a) = &missing[0];
            let others: i128 = postings
                .iter()
                .enumerate()
                .filter(|(j, _)| j != i)
                .map(|(_, p)| value(p))
                .sum();
            let v = i64::try_from(-others).map_err(|_| Error::invalid("amounts are too large"))?;
            check_value(a, postings[*i].amount_cents, v)?;
            postings[*i].value_cents = Some(v);
        }
        _ => {
            for (i, a) in &missing {
                let rate = rate_for(conn, &a.currency, input.date)?;
                postings[*i].value_cents = Some(rate.value_of(postings[*i].amount_cents));
            }
            // Rounding each value can leave a cent or two over; the largest
            // converted posting absorbs it.
            let residual: i128 = postings.iter().map(value).sum();
            if residual != 0 && residual.unsigned_abs() <= missing.len() as u128 {
                let (i, _) = missing
                    .iter()
                    .max_by_key(|(i, _)| postings[*i].amount_cents.unsigned_abs())
                    .unwrap();
                let v = postings[*i].value_cents.unwrap() - residual as i64;
                postings[*i].value_cents = Some(v);
            }
        }
    }
    let sum: i128 = postings.iter().map(value).sum();
    if sum != 0 {
        return Err(Error::invalid(
            if postings.iter().any(|p| p.value_cents.is_some()) {
                format!(
                    "postings must sum to zero in the book's currency ({book}); their values sum to {sum} cents"
                )
            } else {
                format!("postings must sum to zero; they sum to {sum} cents")
            },
        ));
    }
    if postings.iter().all(|p| p.amount_cents == 0) {
        return Err(Error::invalid("all postings are zero"));
    }
    Ok(postings)
}

/// A value must go the same way as its amount.
fn check_value(a: &Account, amount: i64, value: i64) -> Result<()> {
    if amount.signum() != value.signum() {
        return Err(Error::invalid(format!(
            "'{}': {amount} cents of {} can't be worth {value} cents of the book's currency",
            a.name, a.currency
        )));
    }
    Ok(())
}

/// An exchange rate in whole units (1 USD = 1.35 CAD), and how the two
/// currencies' smallest units compare.
struct Rate {
    rate: f64,
    book_unit: f64,
    unit: f64,
}

impl Rate {
    /// Smallest units of the book's currency that `amount` is worth.
    fn value_of(&self, amount: i64) -> i64 {
        (amount as f64 * self.rate * self.book_unit / self.unit).round() as i64
    }

    /// Smallest units of the other currency that `value` is worth.
    fn amount_for(&self, value: i64) -> i64 {
        (value as f64 / self.rate * self.unit / self.book_unit).round() as i64
    }
}

/// The rate for `currency` nearest `date` (on or before it preferred).
fn rate_for(conn: &Connection, currency: &str, date: NaiveDate) -> Result<Rate> {
    conn.query_row(
        "SELECT r.rate, (SELECT unit FROM v_book), COALESCE(c.unit, 100)
         FROM v_rates r LEFT JOIN currencies c ON c.code = r.currency
         WHERE r.currency = ?1
         ORDER BY r.date > ?2, abs(julianday(r.date) - julianday(?2)), r.date DESC LIMIT 1",
        params![currency, date.to_string()],
        |r| {
            Ok(Rate {
                rate: r.get(0)?,
                book_unit: r.get::<_, i64>(1)? as f64,
                unit: r.get::<_, i64>(2)? as f64,
            })
        },
    )
    .optional()?
    .ok_or_else(|| {
        Error::invalid(format!(
            "no exchange rate for {currency} is known; record one with price.set, e.g. {{\"date\":\"{date}\",\"currency\":\"{currency}\",\"rate\":1.35}}, or give value_cents"
        ))
    })
}

fn book_currency(conn: &Connection) -> Result<String> {
    Ok(conn.query_row(
        "SELECT value FROM book_settings WHERE key = 'currency'",
        [],
        |r| r.get(0),
    )?)
}

fn price_get(conn: &Connection, date: &str, currency: &str) -> Result<Option<f64>> {
    Ok(conn
        .query_row(
            "SELECT rate FROM prices WHERE date = ?1 AND currency = ?2",
            params![date, currency],
            |r| r.get(0),
        )
        .optional()?)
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
        "INSERT INTO postings (transaction_id, account_id, amount_cents, value_cents, memo, cleared)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    for p in postings {
        stmt.execute(params![
            txn_id,
            p.account_id,
            p.amount_cents,
            p.value_cents,
            p.memo,
            p.cleared
        ])?;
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
            // Changes logged before currencies existed carry none.
            if !account.currency.is_empty() {
                conn.execute(
                    "UPDATE accounts SET currency = ?1 WHERE id = ?2",
                    params![account.currency, account.id],
                )?;
            }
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
        Inverse::RestoreBookCurrency { currency, accounts } => {
            conn.execute(
                "UPDATE book_settings SET value = ?1 WHERE key = 'currency'",
                [currency],
            )?;
            for id in accounts {
                conn.execute(
                    "UPDATE accounts SET currency = ?1 WHERE id = ?2",
                    params![currency, id],
                )?;
            }
        }
        Inverse::RestorePrice {
            date,
            currency,
            rate,
        } => match rate {
            Some(r) => {
                conn.execute(
                    "INSERT INTO prices (date, currency, rate) VALUES (?1, ?2, ?3)
                     ON CONFLICT (currency, date) DO UPDATE SET rate = excluded.rate",
                    params![date, currency, r],
                )?;
            }
            None => {
                conn.execute(
                    "DELETE FROM prices WHERE date = ?1 AND currency = ?2",
                    params![date, currency],
                )?;
            }
        },
        Inverse::DeleteTransaction { id } => {
            conn.execute("DELETE FROM transactions WHERE id = ?1", [id])?;
        }
        Inverse::DeleteImportBatch { batch_id } => {
            conn.execute(
                "DELETE FROM transactions WHERE import_row_id IN
                 (SELECT id FROM import_rows WHERE batch_id = ?1)",
                [batch_id],
            )?;
            conn.execute("DELETE FROM import_batches WHERE id = ?1", [batch_id])?;
        }
        Inverse::RestorePluginData {
            plugin_id,
            collection,
            key,
            value,
        } => match value {
            Some(v) => {
                conn.execute(
                    "INSERT INTO plugin_data (plugin_id, collection, key, value_json, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT (plugin_id, collection, key)
                     DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
                    params![plugin_id, collection, key, v.to_string(), Utc::now().to_rfc3339()],
                )?;
            }
            None => {
                conn.execute(
                    "DELETE FROM plugin_data WHERE plugin_id = ?1 AND collection = ?2 AND key = ?3",
                    params![plugin_id, collection, key],
                )?;
            }
        },
        Inverse::RestoreTransaction { transaction: t } => {
            conn.execute("DELETE FROM transactions WHERE id = ?1", [t.id])?;
            conn.execute(
                "INSERT INTO transactions (id, date, payee, memo, import_row_id)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![t.id, t.date.to_string(), t.payee, t.memo, t.import_row_id],
            )?;
            insert_postings(conn, t.id, &t.postings)?;
            // Deleting it unlinked its bank row; link it again.
            if let Some(row) = t.import_row_id {
                conn.execute(
                    "UPDATE import_rows SET transaction_id = ?1 WHERE id = ?2",
                    params![t.id, row],
                )?;
            }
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

fn undo(conn: &Connection, ctx: &Ctx, target: &UndoTarget) -> Result<Vec<i64>> {
    let ids = undo_targets(conn, target)?;
    if ids.is_empty() {
        return Err(Error::NothingToUndo);
    }
    // Newest first, each change's ops in reverse order.
    for id in ids.iter().rev() {
        let inverse_json: String = conn.query_row(
            "SELECT inverse_json FROM changes WHERE id = ?1",
            [id],
            |r| r.get(0),
        )?;
        let ops: Vec<Inverse> = serde_json::from_str(&inverse_json)?;
        for op in ops.iter().rev() {
            apply_inverse(conn, op)?;
        }
    }
    let undo_id = log_change(conn, ctx, "change.undo", &json!({ "changes": ids }), &[])?;
    for id in &ids {
        conn.execute(
            "UPDATE changes SET undone_by = ?1 WHERE id = ?2",
            params![undo_id, id],
        )?;
    }
    Ok(ids)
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
            "SELECT id, name, kind, parent_id, archived, system_key, currency FROM accounts WHERE id = ?1",
            [id],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<i64>>(3)?,
                    r.get::<_, bool>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, String>(6)?,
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
        currency: row.6,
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
        "SELECT account_id, amount_cents, memo, cleared, value_cents FROM postings
         WHERE transaction_id = ?1 ORDER BY id",
    )?;
    let postings = stmt
        .query_map([id], |r| {
            Ok(Posting {
                account_id: r.get(0)?,
                amount_cents: r.get(1)?,
                memo: r.get(2)?,
                cleared: r.get(3)?,
                value_cents: r.get(4)?,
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
