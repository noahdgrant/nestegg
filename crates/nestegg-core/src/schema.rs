use rusqlite::Connection;

use crate::error::Result;

/// Ordered migrations; index + 1 is the schema version stored in `user_version`.
const MIGRATIONS: &[&str] = &[V1, V2, V3];

/// v_accounts gains `path`: the names from the top account down, joined by
/// ":" (Expenses:Food:Groceries), so same-named accounts can be told apart.
const V3: &str = r#"
DROP VIEW v_accounts;
CREATE VIEW v_accounts AS
WITH RECURSIVE tree(id, path) AS (
    SELECT id, name FROM accounts WHERE parent_id IS NULL
    UNION ALL
    SELECT a.id, tree.path || ':' || a.name FROM accounts a JOIN tree ON a.parent_id = tree.id
)
SELECT a.id, a.name, a.kind, a.parent_id, a.archived, a.system_key, COALESCE(tree.path, a.name) AS path
FROM accounts a LEFT JOIN tree ON tree.id = a.id;
"#;

const V2: &str = r#"
CREATE TABLE import_batches (
    id           INTEGER PRIMARY KEY,
    account_id   INTEGER NOT NULL REFERENCES accounts(id),
    file_name    TEXT NOT NULL,
    parser       TEXT NOT NULL,
    imported_at  TEXT NOT NULL
);

CREATE TABLE import_rows (
    id              INTEGER PRIMARY KEY,
    batch_id        INTEGER NOT NULL REFERENCES import_batches(id) ON DELETE CASCADE,
    account_id      INTEGER NOT NULL REFERENCES accounts(id),
    raw_json        TEXT NOT NULL,
    fingerprint     TEXT NOT NULL,
    transaction_id  INTEGER REFERENCES transactions(id) ON DELETE SET NULL,
    UNIQUE (account_id, fingerprint)
);

-- Storage for mods: documents keyed by (mod, collection, key).
CREATE TABLE mod_data (
    mod_id      TEXT NOT NULL,
    collection  TEXT NOT NULL,
    key         TEXT NOT NULL,
    value_json  TEXT NOT NULL,
    updated_at  TEXT NOT NULL,
    PRIMARY KEY (mod_id, collection, key)
);

CREATE VIEW v_import_rows AS
SELECT r.id AS import_row_id, r.batch_id, r.account_id, b.file_name, b.parser, b.imported_at,
       json_extract(r.raw_json, '$.date') AS date,
       json_extract(r.raw_json, '$.amount_cents') AS amount_cents,
       json_extract(r.raw_json, '$.payee') AS payee,
       r.fingerprint, r.transaction_id
FROM import_rows r
JOIN import_batches b ON b.id = r.batch_id;
"#;

const V1: &str = r#"
CREATE TABLE accounts (
    id          INTEGER PRIMARY KEY,
    name        TEXT NOT NULL,
    kind        TEXT NOT NULL CHECK (kind IN ('asset','liability','income','expense','equity')),
    parent_id   INTEGER REFERENCES accounts(id),
    archived    INTEGER NOT NULL DEFAULT 0,
    system_key  TEXT UNIQUE
);

CREATE TABLE transactions (
    id             INTEGER PRIMARY KEY,
    date           TEXT NOT NULL,
    payee          TEXT NOT NULL DEFAULT '',
    memo           TEXT,
    import_row_id  INTEGER
);
CREATE INDEX transactions_date ON transactions(date);

CREATE TABLE postings (
    id              INTEGER PRIMARY KEY,
    transaction_id  INTEGER NOT NULL REFERENCES transactions(id) ON DELETE CASCADE,
    account_id      INTEGER NOT NULL REFERENCES accounts(id),
    amount_cents    INTEGER NOT NULL,
    memo            TEXT,
    cleared         INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX postings_transaction ON postings(transaction_id);
CREATE INDEX postings_account ON postings(account_id);

CREATE TABLE changes (
    id            INTEGER PRIMARY KEY,
    at            TEXT NOT NULL,
    actor         TEXT NOT NULL,
    action        TEXT NOT NULL,
    args_json     TEXT NOT NULL,
    inverse_json  TEXT NOT NULL,
    group_id      TEXT,
    undone_by     INTEGER REFERENCES changes(id)
);
CREATE INDEX changes_group ON changes(group_id);

INSERT INTO accounts (name, kind, system_key) VALUES ('Uncategorized', 'expense', 'uncategorized');

-- Stable read-only views. Mods and agents query these, not the tables.

CREATE VIEW v_accounts AS
SELECT id, name, kind, parent_id, archived, system_key FROM accounts;

CREATE VIEW v_postings AS
SELECT p.id AS posting_id, p.transaction_id, t.date, t.payee, t.memo AS transaction_memo,
       p.account_id, a.name AS account_name, a.kind AS account_kind,
       p.amount_cents, p.memo, p.cleared
FROM postings p
JOIN transactions t ON t.id = p.transaction_id
JOIN accounts a ON a.id = p.account_id;

CREATE VIEW v_balances AS
SELECT a.id AS account_id, a.name AS account_name, a.kind, a.archived,
       COALESCE(SUM(p.amount_cents), 0) AS balance_cents
FROM accounts a
LEFT JOIN postings p ON p.account_id = a.id
GROUP BY a.id;

-- Simple mode: one row per posting on an asset or liability account, with the
-- other side shown as the category. Transfers appear in both accounts.
CREATE VIEW v_transactions AS
SELECT t.id AS transaction_id, t.date, t.payee, t.memo,
       p.account_id, a.name AS account_name,
       p.amount_cents, p.cleared,
       CASE WHEN o.n = 1 THEN o.other_id END AS category_id,
       CASE WHEN o.n = 1 THEN o.other_name ELSE 'Split' END AS category_name,
       CASE WHEN o.n = 1 AND o.other_kind IN ('asset','liability') THEN 1 ELSE 0 END AS is_transfer,
       t.import_row_id
FROM postings p
JOIN transactions t ON t.id = p.transaction_id
JOIN accounts a ON a.id = p.account_id AND a.kind IN ('asset','liability')
JOIN (
    SELECT x.id AS posting_id,
           COUNT(y.id) AS n,
           MIN(y.account_id) AS other_id,
           MIN(ya.name) AS other_name,
           MIN(ya.kind) AS other_kind
    FROM postings x
    JOIN postings y ON y.transaction_id = x.transaction_id AND y.id <> x.id
    JOIN accounts ya ON ya.id = y.account_id
    GROUP BY x.id
) o ON o.posting_id = p.id;
"#;

pub(crate) fn migrate(conn: &mut Connection) -> Result<()> {
    let current: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(current as usize) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", (i + 1) as i64)?;
        tx.commit()?;
    }
    Ok(())
}
