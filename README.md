# <img src="docs/logo.svg" width="40" height="40" alt="" align="top" /> Nestegg

Household finance app built from a small, correct core plus plugins. The app ships a simple default UI,
and you ask an AI agent to customize the rest: layouts, views, charts, classifiers, budgeting.

- **Core (Rust):** postings ledger, CSV import staging with de-duplication, events, plugin storage,
  typed actions with an undo log, read-only query views. SQLite storage.
- **Plugins (JavaScript, sandboxed):** everything else, including the CSV parser, the import review queue,
  the category classifier and budgeting. Installed by default, replaceable.
- **Agent access:** ask the Claude desktop app about your money through Nestegg's MCP server, or have
  Claude Code, Codex or another coding agent drive the `nestegg` CLI, taught by a skill and a guide
  generated from your install.

Spec: https://claude.ai/artifact/NcNZBeLeSDdTc6YhTvpxUY

![Accounts page](docs/accounts.png)

## Status

Working today (milestones 1 to 6):

- Accounts and double-entry transactions; the core rejects postings that don't sum to zero.
- Simple form (account, amount, category) or detailed postings; no category means Uncategorized.
- Currencies: the book has one, which the app asks for the first time it opens a new book
  (or `nestegg action book.set_currency '{"currency":"CAD"}'` before the first transaction),
  and any account can hold another. Amounts stay in the account's currency; each posting
  in another currency also records its worth in the book's, and transactions balance on that.
  Rates come from transfers between currencies and `price.set`; reports and totals are in the
  book's currency.
- Every change is logged with its inverse. Undo works on the last change, one change, or a group.
  Each CLI command is one group, so undoing an import also undoes what plugins did in reaction.
- Backups: a copy of the book each time the app starts, once a day when commands run and before a
  schema upgrade, keeping the newest 10 (`backups_kept` in `settings.json`; 0 turns them off).
  `nestegg backup [path]`, `nestegg backups` and `nestegg restore <file>`; a restore checks the
  file and backs up the current book first.
- The book lives in `~/.local/share/nestegg/book.sqlite` unless you choose a folder: Settings in the
  app, or `nestegg location ~/Documents/Nestegg`. The book and its backups move there; a folder
  that already holds a book switches to that one. Saved as `book` in `settings.json`, which the
  command line, `nestegg serve` and the desktop app all follow.
- Export: `nestegg export --format csv` (one row per posting) or `--format ledger` (a journal
  hledger and ledger-cli read, with account types, exchange rates and other currencies; CI checks
  hledger loads it with the same balances).
- CSV import with duplicate detection (bank id when present, otherwise date + amount + payee +
  position among identical rows in the file).
- Plugins in `~/.config/nestegg/plugins`, each in its own QuickJS sandbox with a 64 MB memory limit and a
  5 second time limit per call. No file, network or process access.
- Default plugins: `generic-csv` (column mapping saved per account), `history-classifier` (suggests
  categories from past choices), `import-review` (queue of imported transactions to approve, with a
  page to import files), `accounts-sidebar`, `register`, `budget` (monthly targets for categories,
  groups of them and accounts you save into: a percent of income or a fixed amount or a range, with
  one-month overrides; it can cover only some accounts, such as the joint ones, and count transfers
  to your other accounts as a category, such as Fun money), `spending-chart` (stacked monthly spending by category, or by top-level group such as a plan's parts, against the budget),
  `investments` (an Investments page: what you put into each TFSA, RRSP or other investment account, what
  it's worth, growth, value over time, an Update value box, and TFSA/RRSP/FHSA contribution room),
  `goals` (a Goals page: what you're saving for, by when, how much is set aside, and what to save each month;
  each month's amount becomes a saving target for the goal's account in the budget),
  `journal` (a Journal page: every transaction with all its postings, filtered by account, month or
  text, and an editor for a transaction's postings, to split it across categories or record anything
  the simple form can't),
  `exchange-rates` (an Exchange rates page: each other currency's latest rate and history, from
  rates you set and from transfers between currencies, with a form to add, change or remove rates),
  `transfer-matcher` (merges a transfer between your own accounts that was imported from both
  accounts' CSVs, such as a card payment, into one transaction so it isn't counted twice),
  and three budget plans to start from on the Budget page: `conscious-spending-plan` (from Ramit
  Sethi's *I Will Teach You to Be Rich*), `pay-yourself-first` (from David Chilton's *The Wealthy
  Barber*) and `fifty-thirty-twenty` (from Elizabeth Warren and Amelia Warren Tyagi's *All Your Worth*). Make your own plan there too, or press Customize on one of these to
  change it; a part can be a share of income or a set amount per month.
- Web UI (`nestegg serve`): pages built from `layouts/main.json`, each region a plugin's page in a
  sandboxed iframe. Editing a plugin or the layout reloads the browser; a broken layout keeps the last
  good one and shows the error. Changes made from the CLI show up in the open app within a second.
- Agent access: `nestegg mcp` (an MCP server for the Claude desktop app and other chat apps, also
  packed as a Claude Desktop extension), `nestegg skill install`, `nestegg guide`, dry runs that include what plugins would do,
  `nestegg check` reporting plugin, layout and page-script errors (including errors pages hit in the
  app), and `nestegg screenshot <page>` so agents can see the pages they build.

## Ask Claude about your money

The Claude desktop app (macOS and Windows) can read your book and make changes for you: "how much
did we spend on groceries this year?", "categorize last month's imports", "are we on budget?".

1. Download `Nestegg_<version>_claude_macos.mcpb` or `Nestegg_<version>_claude_windows_x64.mcpb` from
   the [latest release](https://github.com/noahdgrant/nestegg/releases/latest).
2. Double-click it (or drag it into Claude's window, or use Settings > Extensions > Advanced
   settings > Install Extension), and press Install.
3. Start a new chat and ask away.

It uses the same book as the Nestegg app. Claude's changes go through the same checks as yours,
show up in the app right away, are recorded as made by `agent`, and can be undone from the app or by
asking Claude to undo them. Claude asks before it uses a tool unless you tell it to always allow
that tool. Anything Claude reads from your book is sent to Anthropic as part of the chat. Updates
aren't automatic: install the new version's `.mcpb` when you update Nestegg.

Other chat apps that run local MCP servers, such as the ChatGPT desktop app, can use the `nestegg`
command line: add a server whose command is `nestegg` with the argument `mcp`. The extension and
`nestegg mcp` offer read-only SQL, balances, core actions, plugin commands, CSV import, the change
log, undo and backups, plus a [guide for chat apps](crates/nestegg-server/chat-guide.md) generated
from your install. Changing plugins, pages or the layout still needs a coding agent (below).

## Let an agent change it

```sh
nestegg skill install    # ~/.claude/skills/nestegg and ~/.agents/skills/nestegg
```

Then ask Claude or Codex, from any folder, things like "categorize last month's imports" or "add a
page with my spending by category". The skill teaches the agent the workflow: read `nestegg guide`,
preview with `--dry-run`, group its changes so one `nestegg undo --undo-group <id>` reverts them, run
`nestegg check` after editing plugins, look at the pages it changed with `nestegg screenshot`, and tell
you what it changed.

`nestegg screenshot` renders a page in light and dark with a browser you already have (Chrome,
Chromium or Edge; set `NESTEGG_BROWSER` to pick one). Steps (`--click`, `--state`, `--steps`) capture
the page after clicks and form entries; they run on a temporary copy of the book. Under WSL, install Chromium inside WSL; a
Playwright download in `~/.cache/ms-playwright` also works.

`nestegg guide` is generated from your install: paths, every action with an example, every view with
its columns, the installed plugins with their commands, and how to write plugins, pages and layouts. The app
also writes it to `~/.config/nestegg/AGENTS.md` (with a `CLAUDE.md` that includes it) for agents
started in that folder. Its fixed text is [crates/nestegg-server/guide.md](crates/nestegg-server/guide.md);
the skill is [crates/nestegg-cli/skills/nestegg/SKILL.md](crates/nestegg-cli/skills/nestegg/SKILL.md).

## Moving from GnuCash

```sh
nestegg import-gnucash ~/HouseholdFinances.gnucash --dry-run   # check, save nothing
nestegg import-gnucash ~/HouseholdFinances.gnucash
```

Reads GnuCash's XML book (the default format, compressed or not) into a new book: the account
tree, transactions and cleared status. GnuCash's Imbalance account becomes Uncategorized, hidden
accounts are archived, and every balance is checked against GnuCash; if any differs, nothing is
saved. Accounts in other currencies come across with their amounts, and GnuCash's exchange
rates with them. Not imported: investments (stock and mutual fund accounts), scheduled
transactions, budgets and business records; the report lists what was skipped. SQLite books need
to be saved as XML first (File > Save As).

## Install

### Desktop app

Download the installer for your computer from the
[latest release](https://github.com/noahdgrant/nestegg/releases/latest) and open it like any other
app. It uses the same book and settings as the `nestegg` command line, so you can use both.

| Computer | Installer |
| --- | --- |
| Linux (x86-64) | `Nestegg_<version>_amd64.deb`, `Nestegg-<version>-1.x86_64.rpm` or `Nestegg_<version>_amd64.AppImage` |
| Linux (ARM64) | `Nestegg_<version>_arm64.deb`, `Nestegg-<version>-1.aarch64.rpm` or `Nestegg_<version>_aarch64.AppImage` |
| Mac with Apple silicon | `Nestegg_<version>_aarch64.dmg` |
| Mac with an Intel chip | `Nestegg_<version>_x64.dmg` |
| Windows | `Nestegg_<version>_x64-setup.exe` or `Nestegg_<version>_x64_en-US.msi` |

The installers aren't signed. On a Mac, open the app the first time with right-click (or
Control-click) > Open, and confirm. If macOS says the app is damaged, run
`xattr -dr com.apple.quarantine /Applications/Nestegg.app` once. On Windows, SmartScreen may warn;
choose More info > Run anyway. Each installer has a `.sha256` file to check it against.

To build it yourself, install [Tauri's prerequisites](https://v2.tauri.app/start/prerequisites/)
and run `cargo tauri build` in `desktop/`.

### Command line

Download the archive for your computer from the
[latest release](https://github.com/noahdgrant/nestegg/releases/latest), unpack it, and put
`nestegg` (`nestegg.exe` on Windows) somewhere on your `PATH`:

| Computer | Archive |
| --- | --- |
| Linux (x86-64) | `nestegg-<version>-x86_64-unknown-linux-gnu.tar.gz` |
| Linux (ARM64) | `nestegg-<version>-aarch64-unknown-linux-gnu.tar.gz` |
| Mac with Apple silicon | `nestegg-<version>-aarch64-apple-darwin.tar.gz` |
| Mac with an Intel chip | `nestegg-<version>-x86_64-apple-darwin.tar.gz` |
| Windows | `nestegg-<version>-x86_64-pc-windows-msvc.zip` |

```sh
tar xzf nestegg-*.tar.gz
sudo mv nestegg-*/nestegg /usr/local/bin/    # or ~/.local/bin
nestegg --version
```

The binaries aren't signed. On a Mac, macOS blocks a downloaded binary the first time; clear the
quarantine flag with `xattr -d com.apple.quarantine /usr/local/bin/nestegg`. On Windows,
SmartScreen may warn; choose More info > Run anyway. Each archive has a `.sha256` file to check it
against.

With a Rust toolchain you can install from crates.io instead, or build this checkout:

```sh
cargo install nestegg --locked
cargo install --locked --path crates/nestegg-cli    # from a clone
```

The screenshot command uses a browser you already have (Chrome, Chromium or Edge); everything
else needs nothing besides the binary.

## Run the app

```sh
nestegg serve          # http://127.0.0.1:7420/
```

The first time, a welcome walks you through it: start fresh (your currency, then your bank accounts
and spending categories from a starter list, then importing a first bank CSV), move from GnuCash
(choose the file, see what it will bring over, import; one undo removes it), or look around first.

The book lives at `~/.local/share/nestegg/book.sqlite` and plugins and layouts in `~/.config/nestegg`
(override with `NESTEGG_BOOK` and `NESTEGG_CONFIG`), with backups in `~/.local/share/nestegg/backups`.
Default plugins and the default layout are copied
there on first run. On each start Nestegg updates the default plugins nobody edited and adds new
default pages to the layout; edited plugins are kept, and `nestegg update` lists them (`--force <plugin>`
replaces one after backing it up). `.nestegg-defaults.json` records what was installed, so a
default plugin or page you removed stays removed. Turn the startup update off with
`{"auto_update_defaults": false}` in `~/.config/nestegg/settings.json`.

The **Plugins** button in the app lists every installed plugin and turns each on or off
(`nestegg plugins on|off <id>` does the same). A plugin that's off doesn't run, react to changes or
show its page; its files and data are kept. The list is `disabled_plugins` in `settings.json`.

## Try it from the command line

```sh
export NESTEGG_BOOK=/tmp/demo.sqlite NESTEGG_CONFIG=/tmp/demo-config
nestegg action account.create '{"name":"Chequing","kind":"asset"}'      # id 2
nestegg action account.create '{"name":"Groceries","kind":"expense"}'   # id 3

# First import for an account needs the column mapping; it's saved after that.
nestegg import bank.csv --account 2 \
  --mapping '{"date":"Date","amount":"Amount","payee":"Description"}'

nestegg run import-review list
nestegg run import-review approve '{"transaction_id":1,"category_id":3}'
nestegg run import-review approve_all '{"min_confidence":0.8}'

nestegg query "SELECT date, payee, amount_cents, category_name FROM v_transactions"
nestegg balances
nestegg undo
```

Amounts are whole numbers of the currency's smallest unit: cents for most, yen for JPY (columns are still named `_cents`). In simple form the amount is from the account's side: negative is money out.
See [generic-csv/main.js](crates/nestegg-plugins/plugins/generic-csv/main.js) for every mapping option (debit/credit columns,
date formats, credit cards that show purchases as positive, and so on).

## Writing a plugin

A plugin is a folder with `manifest.json` and `main.js`. It sets functions on `plugin` and calls `nestegg`:

| | |
| --- | --- |
| `plugin.parse(text, options)` | parser: return rows `{date, amount_cents, payee, memo?, bank_id?}` |
| `plugin.onEvent(name, payload)` | react to events listed in the manifest |
| `plugin.commands.<name>(args)` | run with `nestegg run <plugin> <name> '<json>'`; describe it in the manifest's `commands` |
| `nestegg.query(sql)` | read-only; only `v_*` views and views published by plugins |
| `nestegg.action(name, args)` | core actions listed in `permissions.actions` |
| `nestegg.db.get/put/delete/list` | the plugin's own documents, undoable |

A plugin with `"ui": "index.html"` in its manifest can be placed in a layout. Its page loads the kit and
talks to the book through `nestegg`, with the same permissions as the plugin:

```html
<link rel="stylesheet" href="/kit/kit.css">
<script src="/kit/kit.js"></script>
<script src="my-view.js"></script>
```

`nestegg.query`, `nestegg.action`, `nestegg.command` (the plugin's own `main.js` commands),
`nestegg.importFile`, `nestegg.state.get/set/on` (shared by every region on the page, e.g.
`account_id`), `nestegg.onData` (called after any change), plus `el`, `svg`, `money`, `moneyText` and
`parseMoney` helpers, and `--series-1`…`--series-8` chart colors in the kit CSS.
See [kit.js](crates/nestegg-server/web/kit.js). Plugin pages have no network access; scripts and styles must
be files in the plugin folder or the kit.

Layouts (`~/.config/nestegg/layouts/main.json`):

```json
{ "title": "Nestegg",
  "pages": [{ "id": "accounts", "title": "Accounts", "columns": "280px 1fr",
              "regions": [{ "plugin": "accounts-sidebar" }, { "plugin": "register" }] }] }
```

Events: `transaction.imported`, `transaction.changed`, `import.completed`. Plugins publish views from their
documents with `views` in the manifest. `nestegg check` loads every plugin and reports problems.

**Interfaces** let plugins work together without knowing each other. A plugin declares
`"provides": {"suggestions": "<one of its views>"}`; a plugin that reads them declares
`"uses": {"suggestions": ["transaction_id", "category_id", ...]}`. The host builds `i_suggestions`, every
provider's rows combined with a `source` column naming the plugin. It exists (empty) even when nothing
provides it, and a provider missing a needed column is reported and left out. The default classifier
provides `suggestions` and the review queue uses it, so another classifier can be added alongside.

## Layout

- `crates/nestegg-core`: ledger, import staging, plugin storage, actions, undo, views
- `crates/nestegg-plugins`: plugin host (QuickJS sandbox, permissions, event delivery)
- `crates/nestegg-server`: local web server, shell page and UI kit (`web/`), agent guide
- `crates/nestegg-cli`: the `nestegg` binary (CLI, `serve` and the `mcp` server)
- `crates/nestegg-gnucash`: the GnuCash import
- `crates/nestegg-cli/skills/nestegg`: the agent skill
- `packaging/mcpb`: the Claude Desktop extension's manifest and the script that packs it around a `nestegg` binary
- `crates/nestegg-plugins/plugins/`, `crates/nestegg-server/layouts/`: the default plugins and
  layout, built into the binary and copied into the config folder when missing

## Contributing

Work from a clone with `cargo run -q -- <command>` in place of `nestegg <command>`.

CI runs `cargo fmt --check`, `cargo clippy -- -D warnings` and the tests on every push and pull request.
Commit messages follow [Conventional Commits](https://www.conventionalcommits.org/) (`feat:`, `fix:`,
`docs:`, `ci:` ...): release-please reads them to open a release pull request with the next version
and changelog, and merging that pull request tags the release.

## License

[MIT](LICENSE)
