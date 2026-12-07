use rusqlite::Connection;

use crate::error::Result;

/// Ordered migrations; index + 1 is the schema version stored in `user_version`.
const MIGRATIONS: &[&str] = &[V1, V2, V3, V4, V5, V6, V7];

/// The schema version a fully migrated book has.
pub(crate) const LATEST: i64 = MIGRATIONS.len() as i64;

/// Currencies. The book has one currency, which transactions balance in and
/// reports use. An account can hold another currency: its postings' amounts
/// are in that currency and each also carries `value_cents`, its worth in the
/// book's currency (NULL when the account is in the book's currency, where
/// the value is the amount). Rates come from `prices` and from transactions
/// that moved money between currencies.
const V4: &str = r#"
CREATE TABLE book_settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
INSERT INTO book_settings (key, value) VALUES ('currency', 'USD');

ALTER TABLE accounts ADD COLUMN currency TEXT NOT NULL DEFAULT 'USD';
ALTER TABLE postings ADD COLUMN value_cents INTEGER;

-- How many cents of the book's currency one cent of `currency` was worth.
CREATE TABLE prices (
    date      TEXT NOT NULL,
    currency  TEXT NOT NULL,
    rate      REAL NOT NULL CHECK (rate > 0),
    PRIMARY KEY (currency, date)
);

DROP VIEW v_accounts;
DROP VIEW v_postings;
DROP VIEW v_balances;
DROP VIEW v_transactions;

CREATE VIEW v_book AS
SELECT (SELECT value FROM book_settings WHERE key = 'currency') AS currency;

CREATE VIEW v_accounts AS
WITH RECURSIVE tree(id, path) AS (
    SELECT id, name FROM accounts WHERE parent_id IS NULL
    UNION ALL
    SELECT a.id, tree.path || ':' || a.name FROM accounts a JOIN tree ON a.parent_id = tree.id
)
SELECT a.id, a.name, a.kind, a.parent_id, a.archived, a.system_key, COALESCE(tree.path, a.name) AS path,
       a.currency
FROM accounts a LEFT JOIN tree ON tree.id = a.id;

-- amount_cents is in the account's currency; value_cents in the book's.
CREATE VIEW v_postings AS
SELECT p.id AS posting_id, p.transaction_id, t.date, t.payee, t.memo AS transaction_memo,
       p.account_id, a.name AS account_name, a.kind AS account_kind,
       p.amount_cents, p.memo, p.cleared,
       a.currency, COALESCE(p.value_cents, p.amount_cents) AS value_cents
FROM postings p
JOIN transactions t ON t.id = p.transaction_id
JOIN accounts a ON a.id = p.account_id;

-- Rates in book-currency cents per cent of `currency`: set ones, and the
-- rates money was actually exchanged at, from transfers between an account
-- in the book's currency and one in another (values Nestegg worked out from
-- a rate don't count, or rounding would feed back into later rates).
CREATE VIEW v_rates AS
SELECT date, currency, rate, 'price' AS source FROM prices
UNION ALL
SELECT t.date, a.currency, CAST(p.value_cents AS REAL) / p.amount_cents, 'transaction'
FROM postings p
JOIN transactions t ON t.id = p.transaction_id
JOIN accounts a ON a.id = p.account_id AND a.kind IN ('asset', 'liability')
WHERE p.value_cents IS NOT NULL AND p.amount_cents <> 0 AND p.value_cents <> 0
  AND EXISTS (
    SELECT 1 FROM postings q JOIN accounts qa ON qa.id = q.account_id
    WHERE q.transaction_id = p.transaction_id AND q.value_cents IS NULL
      AND qa.kind IN ('asset', 'liability')
  );

-- balance_cents is in the account's currency; book_cents is that balance in
-- the book's currency at the latest rate (NULL if no rate is known).
CREATE VIEW v_balances AS
SELECT a.id AS account_id, a.name AS account_name, a.kind, a.archived,
       COALESCE(SUM(p.amount_cents), 0) AS balance_cents,
       a.currency,
       CASE WHEN a.currency = (SELECT currency FROM v_book) THEN COALESCE(SUM(p.amount_cents), 0)
            ELSE CAST(ROUND(COALESCE(SUM(p.amount_cents), 0) *
                 (SELECT r.rate FROM v_rates r WHERE r.currency = a.currency ORDER BY r.date DESC LIMIT 1)) AS INTEGER)
       END AS book_cents
FROM accounts a
LEFT JOIN postings p ON p.account_id = a.id
GROUP BY a.id;

-- Simple mode: one row per posting on an asset or liability account, with the
-- other side shown as the category. Transfers appear in both accounts.
-- amount_cents is in the account's currency, value_cents in the book's.
CREATE VIEW v_transactions AS
SELECT t.id AS transaction_id, t.date, t.payee, t.memo,
       p.account_id, a.name AS account_name,
       p.amount_cents, p.cleared,
       CASE WHEN o.n = 1 THEN o.other_id END AS category_id,
       CASE WHEN o.n = 1 THEN o.other_name ELSE 'Split' END AS category_name,
       CASE WHEN o.n = 1 AND o.other_kind IN ('asset','liability') THEN 1 ELSE 0 END AS is_transfer,
       t.import_row_id,
       a.currency, COALESCE(p.value_cents, p.amount_cents) AS value_cents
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

/// Whether someone has chosen the book's currency. A new book starts in USD
/// but asks on first run; books that already have transactions keep theirs.
const V5: &str = r#"
INSERT INTO book_settings (key, value)
SELECT 'currency_chosen', CASE WHEN EXISTS (SELECT 1 FROM transactions) THEN '1' ELSE '0' END;
"#;

/// Mods are now called plugins: their storage, the actor names in the change
/// log, and the plugin.data.* actions and their undo steps.
const V6: &str = r#"
ALTER TABLE mod_data RENAME TO plugin_data;
ALTER TABLE plugin_data RENAME COLUMN mod_id TO plugin_id;
UPDATE changes SET actor = 'plugin:' || substr(actor, 5) WHERE actor LIKE 'mod:%';
UPDATE changes SET action = 'plugin.data.' || substr(action, 10), args_json = replace(args_json, '"mod_id":', '"plugin_id":')
WHERE action LIKE 'mod.data.%';
UPDATE changes SET inverse_json = replace(replace(inverse_json, '"op":"restore_mod_data"', '"op":"restore_plugin_data"'), '"mod_id":', '"plugin_id":')
WHERE inverse_json LIKE '%"op":"restore_mod_data"%';
"#;

/// Currencies without cents. Amounts are whole numbers of a currency's
/// smallest unit: a cent for most, a yen for JPY, a fils (1/1000) for KWD.
/// The `_cents` columns keep their names. `currencies` lists the ISO 4217
/// currencies whose minor unit isn't a hundredth; any other has two decimals.
/// Rates stay in whole units ("1 USD = 1.35 CAD"), so converting scales by the
/// difference in decimals. Books made before this counted every currency in
/// hundredths, so amounts in the listed currencies are rescaled.
const V7: &str = r#"
CREATE TABLE currencies (
    code      TEXT PRIMARY KEY,
    decimals  INTEGER NOT NULL CHECK (decimals BETWEEN 0 AND 4),
    unit      INTEGER NOT NULL  -- 10^decimals: smallest units per whole unit
) WITHOUT ROWID;
INSERT INTO currencies (code, decimals, unit) VALUES
    ('BIF', 0, 1), ('CLP', 0, 1), ('DJF', 0, 1), ('GNF', 0, 1), ('ISK', 0, 1),
    ('JPY', 0, 1), ('KMF', 0, 1), ('KRW', 0, 1), ('PYG', 0, 1), ('RWF', 0, 1),
    ('UGX', 0, 1), ('UYI', 0, 1), ('VND', 0, 1), ('VUV', 0, 1), ('XAF', 0, 1),
    ('XOF', 0, 1), ('XPF', 0, 1),
    ('BHD', 3, 1000), ('IQD', 3, 1000), ('JOD', 3, 1000), ('KWD', 3, 1000),
    ('LYD', 3, 1000), ('OMR', 3, 1000), ('TND', 3, 1000),
    ('CLF', 4, 10000), ('UYW', 4, 10000);

-- Rescale what was stored in hundredths.
UPDATE postings SET amount_cents = CAST(ROUND(amount_cents *
    (SELECT c.unit / 100.0 FROM accounts a JOIN currencies c ON c.code = a.currency WHERE a.id = postings.account_id)) AS INTEGER)
WHERE account_id IN (SELECT a.id FROM accounts a JOIN currencies c ON c.code = a.currency);
UPDATE postings SET value_cents = CAST(ROUND(value_cents *
    (SELECT c.unit / 100.0 FROM book_settings s JOIN currencies c ON c.code = s.value WHERE s.key = 'currency')) AS INTEGER)
WHERE value_cents IS NOT NULL
  AND EXISTS (SELECT 1 FROM book_settings s JOIN currencies c ON c.code = s.value WHERE s.key = 'currency');
UPDATE import_rows SET raw_json = json_set(raw_json, '$.amount_cents', CAST(ROUND(json_extract(raw_json, '$.amount_cents') *
    (SELECT c.unit / 100.0 FROM accounts a JOIN currencies c ON c.code = a.currency WHERE a.id = import_rows.account_id)) AS INTEGER))
WHERE account_id IN (SELECT a.id FROM accounts a JOIN currencies c ON c.code = a.currency);

DROP VIEW v_book;
DROP VIEW v_accounts;
DROP VIEW v_rates;
DROP VIEW v_balances;

-- decimals: how many digits follow the point; unit: smallest units per
-- whole unit (100 for CAD, 1 for JPY).
CREATE VIEW v_currencies AS
SELECT code, decimals, unit FROM currencies;

CREATE VIEW v_book AS
SELECT s.value AS currency, COALESCE(c.decimals, 2) AS decimals, COALESCE(c.unit, 100) AS unit
FROM book_settings s LEFT JOIN currencies c ON c.code = s.value
WHERE s.key = 'currency';

CREATE VIEW v_accounts AS
WITH RECURSIVE tree(id, path) AS (
    SELECT id, name FROM accounts WHERE parent_id IS NULL
    UNION ALL
    SELECT a.id, tree.path || ':' || a.name FROM accounts a JOIN tree ON a.parent_id = tree.id
)
SELECT a.id, a.name, a.kind, a.parent_id, a.archived, a.system_key, COALESCE(tree.path, a.name) AS path,
       a.currency, COALESCE(c.decimals, 2) AS decimals
FROM accounts a LEFT JOIN tree ON tree.id = a.id LEFT JOIN currencies c ON c.code = a.currency;

-- Book-currency units per unit of `currency` (1 USD = 1.35 CAD): set ones,
-- and the rates money was actually exchanged at, from transfers between an
-- account in the book's currency and one in another (values Nestegg worked
-- out from a rate don't count, or rounding would feed back into later rates).
CREATE VIEW v_rates AS
SELECT date, currency, rate, 'price' AS source FROM prices
UNION ALL
SELECT t.date, a.currency,
       CAST(p.value_cents AS REAL) / p.amount_cents * COALESCE(c.unit, 100) / b.unit, 'transaction'
FROM postings p
JOIN transactions t ON t.id = p.transaction_id
JOIN accounts a ON a.id = p.account_id AND a.kind IN ('asset', 'liability')
LEFT JOIN currencies c ON c.code = a.currency
CROSS JOIN v_book b
WHERE p.value_cents IS NOT NULL AND p.amount_cents <> 0 AND p.value_cents <> 0
  AND EXISTS (
    SELECT 1 FROM postings q JOIN accounts qa ON qa.id = q.account_id
    WHERE q.transaction_id = p.transaction_id AND q.value_cents IS NULL
      AND qa.kind IN ('asset', 'liability')
  );

-- balance_cents is in the account's currency; book_cents is that balance in
-- the book's currency at the latest rate (NULL if no rate is known).
CREATE VIEW v_balances AS
SELECT a.id AS account_id, a.name AS account_name, a.kind, a.archived,
       COALESCE(SUM(p.amount_cents), 0) AS balance_cents,
       a.currency,
       CASE WHEN a.currency = b.currency THEN COALESCE(SUM(p.amount_cents), 0)
            ELSE CAST(ROUND(COALESCE(SUM(p.amount_cents), 0) *
                 (SELECT r.rate FROM v_rates r WHERE r.currency = a.currency ORDER BY r.date DESC LIMIT 1)
                 * b.unit / COALESCE(c.unit, 100)) AS INTEGER)
       END AS book_cents
FROM accounts a
CROSS JOIN v_book b
LEFT JOIN currencies c ON c.code = a.currency
LEFT JOIN postings p ON p.account_id = a.id
GROUP BY a.id;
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
