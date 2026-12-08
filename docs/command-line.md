# The command line

`nestegg` does everything the app does, prints JSON, and works on the same book. It's how scripts
and coding agents use Nestegg. `nestegg --help` lists every command, and `nestegg guide` explains
them with your install's accounts, views and plugins.

## A tour

Try it on a scratch book, so your own is untouched:

```sh
export NESTEGG_BOOK=/tmp/demo.sqlite NESTEGG_CONFIG=/tmp/demo-config
nestegg action account.create '{"name":"Chequing","kind":"asset"}'      # id 2
nestegg action account.create '{"name":"Groceries","kind":"expense"}'   # id 3

# An account's first import needs the column mapping; it's saved after that.
nestegg import bank.csv --account 2 \
  --mapping '{"date":"Date","amount":"Amount","payee":"Description"}'

nestegg run import-review list
nestegg run import-review approve '{"transaction_id":1,"category_id":3}'
nestegg run import-review approve_all '{"min_confidence":0.8}'

nestegg query "SELECT date, payee, amount_cents, category_name FROM v_transactions"
nestegg balances
nestegg undo
```

Amounts are whole numbers of the currency's smallest unit, so `-8743` is $87.43 out. In the simple
form a transaction's amount is from the account's side: negative is money out.

## Commands

| Command | Does |
| --- | --- |
| `nestegg serve` | Run the app at http://127.0.0.1:7420/. |
| `nestegg action <name> '<json>'` | Change the book with a core action; `nestegg actions` lists them. |
| `nestegg import <file> --account <id>` | Import a bank CSV. |
| `nestegg run <plugin> <command> '<json>'` | Run a plugin's command. |
| `nestegg query "<SQL>"`, `nestegg balances` | Read the book. |
| `nestegg log`, `nestegg undo` | Recent changes, and undoing them. |
| `nestegg backup`, `nestegg backups`, `nestegg restore <file>` | Backups (see [Backups](using.md#backups)). |
| `nestegg location [folder]` | Where the book is kept, or move it. |
| `nestegg export --format csv\|ledger` | Write the whole book out. |
| `nestegg import-gnucash <file>` | Import a GnuCash book (see [Moving from GnuCash](gnucash.md)). |
| `nestegg plugins [on\|off <id>]`, `nestegg check`, `nestegg update` | Manage plugins. |
| `nestegg guide`, `nestegg skill install`, `nestegg screenshot <page>` | For coding agents (see [Customize it with a coding agent](agents.md)). |
| `nestegg mcp` | Serve chat apps such as Claude (see [Ask Claude about your money](claude.md)). |

`--dry-run` on `action`, `import` and `run` shows what would happen, including what plugins would
do, and saves nothing. `--book` and `--config` (or `NESTEGG_BOOK` and `NESTEGG_CONFIG`) pick another
book or config folder for one command.
