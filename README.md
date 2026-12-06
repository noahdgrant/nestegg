# Nestegg

Household finance app built from a small, correct core plus mods. The app ships a simple default UI,
and you ask an AI agent to customize the rest: layouts, views, charts, classifiers, budgeting.

- **Core (Rust):** postings ledger, CSV import staging with de-duplication, events, mod storage,
  typed actions with an undo log, read-only query views. SQLite storage.
- **Mods (TypeScript):** everything else, including the import review queue, the category classifier
  and budgeting. Installed by default, replaceable.
- **Agent access:** generated `AGENTS.md`, the `nestegg` CLI and an MCP server.

Spec: https://claude.ai/artifact/NcNZBeLeSDdTc6YhTvpxUY

## Status

Milestone 1 (ledger core) is in progress. Working today:

- Accounts and double-entry transactions; the core rejects postings that don't sum to zero.
- Simple form (account, amount, category) or detailed postings; no category means Uncategorized.
- Every change is logged with its inverse. Undo works on the last change, one change, or a group.
- Dry runs, and read-only SQL over the `v_accounts`, `v_postings`, `v_balances` and `v_transactions` views.

## Try it

```sh
export NESTEGG_BOOK=/tmp/demo.sqlite
cargo run -q -- action account.create '{"name":"Chequing","kind":"asset"}'
cargo run -q -- action account.create '{"name":"Groceries","kind":"expense"}'
cargo run -q -- action transaction.create \
  '{"date":"2026-12-05","payee":"No Frills","account_id":2,"amount_cents":-8743,"category_id":3}'
cargo run -q -- query "SELECT date, payee, amount_cents, category_name FROM v_transactions"
cargo run -q -- balances
cargo run -q -- undo
```

Amounts are integer cents. In simple form the amount is from the account's side: negative is money out.

## Layout

- `crates/nestegg-core`: the core library
- `crates/nestegg-cli`: the `nestegg` binary (CLI, later the server and MCP)
