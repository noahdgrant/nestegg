# Nestegg

Household finance app built from a small, correct core plus mods. The app ships a simple default UI,
and you ask an AI agent to customize the rest: layouts, views, charts, classifiers, budgeting.

- **Core (Rust):** postings ledger, CSV import staging with de-duplication, events, mod storage,
  typed actions with an undo log, read-only query views. SQLite storage.
- **Mods (JavaScript, sandboxed):** everything else, including the CSV parser, the import review queue,
  the category classifier and budgeting. Installed by default, replaceable.
- **Agent access:** the `nestegg` CLI today; a generated `AGENTS.md` and an MCP server later.

Spec: https://claude.ai/artifact/NcNZBeLeSDdTc6YhTvpxUY

## Status

Working today (milestones 1 and 3 from the CLI; no UI yet):

- Accounts and double-entry transactions; the core rejects postings that don't sum to zero.
- Simple form (account, amount, category) or detailed postings; no category means Uncategorized.
- Every change is logged with its inverse. Undo works on the last change, one change, or a group.
  Each CLI command is one group, so undoing an import also undoes what mods did in reaction.
- CSV import with duplicate detection (bank id when present, otherwise date + amount + payee +
  position among identical rows in the file).
- Mods in `~/.config/nestegg/mods`, each in its own QuickJS sandbox with a 64 MB memory limit and a
  5 second time limit per call. No file, network or process access.
- Default mods: `generic-csv` (column mapping saved per account), `history-classifier` (suggests
  categories from past choices), `import-review` (queue of imported transactions to approve).

## Try it

```sh
export NESTEGG_BOOK=/tmp/demo.sqlite NESTEGG_CONFIG=/tmp/demo-config
cargo run -q -- action account.create '{"name":"Chequing","kind":"asset"}'      # id 2
cargo run -q -- action account.create '{"name":"Groceries","kind":"expense"}'   # id 3

# First import for an account needs the column mapping; it's saved after that.
cargo run -q -- import bank.csv --account 2 \
  --mapping '{"date":"Date","amount":"Amount","payee":"Description"}'

cargo run -q -- run import-review list
cargo run -q -- run import-review approve '{"transaction_id":1,"category_id":3}'
cargo run -q -- run import-review approve_all '{"min_confidence":0.8}'

cargo run -q -- query "SELECT date, payee, amount_cents, category_name FROM v_transactions"
cargo run -q -- balances
cargo run -q -- undo
```

Amounts are integer cents. In simple form the amount is from the account's side: negative is money out.
See [mods/generic-csv/main.js](mods/generic-csv/main.js) for every mapping option (debit/credit columns,
date formats, credit cards that show purchases as positive, and so on).

## Writing a mod

A mod is a folder with `manifest.json` and `main.js`. It sets functions on `mod` and calls `nestegg`:

| | |
| --- | --- |
| `mod.parse(text, options)` | parser: return rows `{date, amount_cents, payee, memo?, bank_id?}` |
| `mod.onEvent(name, payload)` | react to events listed in the manifest |
| `mod.commands.<name>(args)` | run with `nestegg run <mod> <name> '<json>'` |
| `nestegg.query(sql)` | read-only; only `v_*` views and views published by mods |
| `nestegg.action(name, args)` | core actions listed in `permissions.actions` |
| `nestegg.db.get/put/delete/list` | the mod's own documents, undoable |

Events: `transaction.imported`, `transaction.changed`, `import.completed`. Mods publish views from their
documents with `views` in the manifest. `nestegg check` loads every mod and reports problems.

**Interfaces** let mods work together without knowing each other. A mod declares
`"provides": {"suggestions": "<one of its views>"}`; a mod that reads them declares
`"uses": {"suggestions": ["transaction_id", "category_id", ...]}`. The host builds `i_suggestions`, every
provider's rows combined with a `source` column naming the mod. It exists (empty) even when nothing
provides it, and a provider missing a needed column is reported and left out. The default classifier
provides `suggestions` and the review queue uses it, so another classifier can be added alongside.

## Layout

- `crates/nestegg-core`: ledger, import staging, mod storage, actions, undo, views
- `crates/nestegg-mods`: mod host (QuickJS sandbox, permissions, event delivery)
- `crates/nestegg-cli`: the `nestegg` binary (CLI, later the server and MCP)
- `mods/`: default mods, copied into the config folder when missing
