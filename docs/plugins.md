# Writing a plugin

Nestegg's core keeps the book: accounts, transactions, the undo log and read-only views. Everything
else is a plugin, from the CSV parser to every page of the app, and you can change any of them or
add your own. Plugins live in `~/.config/nestegg/plugins`, one folder each.

## The built-in plugins

| Plugin | Does |
| --- | --- |
| `accounts-sidebar` | The account list with balances. |
| `budget` | Monthly targets and the Budget page (see [Budgeting](using.md#budgeting)). |
| `conscious-spending-plan`, `fifty-thirty-twenty`, `pay-yourself-first` | Budget plans to start from. Each is only a `manifest.json`. |
| `exchange-rates` | The Exchange rates page. |
| `generic-csv` | Parses bank CSVs, with the column mapping saved per account. [main.js](../crates/nestegg-plugins/plugins/generic-csv/main.js) lists every mapping option: debit and credit columns, date formats, cards that show purchases as positive, and more. |
| `goals` | The Goals page. |
| `history-classifier` | Suggests categories from past choices. |
| `import-review` | The import page and the review queue. |
| `investments` | The Investments page and contribution room. |
| `journal` | The Journal page and the postings editor. |
| `register` | An account's transactions. |
| `spending-chart` | The Spending page. |
| `transfer-matcher` | Merges a transfer imported from both accounts' CSVs into one transaction. |

## A plugin

A plugin is a folder with `manifest.json` and `main.js`. Each runs in its own QuickJS sandbox with a
64 MB memory limit and a 5 second time limit per call, and no file, network or process access.
`main.js` sets functions on `plugin` and calls `nestegg`:

| | |
| --- | --- |
| `plugin.parse(text, options)` | A parser: return rows `{date, amount_cents, payee, memo?, bank_id?}`. |
| `plugin.onEvent(name, payload)` | React to the events listed in the manifest. |
| `plugin.commands.<name>(args)` | Run with `nestegg run <plugin> <name> '<json>'`; describe it in the manifest's `commands`. |
| `nestegg.query(sql)` | Read-only; only `v_*` views and views published by plugins. |
| `nestegg.action(name, args)` | Core actions listed in the manifest's `permissions.actions`. |
| `nestegg.db.get/put/delete/list` | The plugin's own documents, which undo covers. |

Events: `transaction.imported`, `transaction.changed`, `import.completed`. Plugins publish views
from their documents with `views` in the manifest.

Amounts are whole numbers of the currency's smallest unit: cents for most currencies, yen for JPY
(columns are still named `_cents`).

## Pages

A plugin with `"ui": "index.html"` in its manifest can be placed in a layout. Its page loads the
kit and talks to the book through `nestegg`, with the same permissions as the plugin:

```html
<link rel="stylesheet" href="/kit/kit.css">
<script src="/kit/kit.js"></script>
<script src="my-view.js"></script>
```

The kit offers `nestegg.query`, `nestegg.action`, `nestegg.command` (the plugin's own commands),
`nestegg.importFile`, `nestegg.state.get/set/on` (shared by every region on the page, such as
`account_id`) and `nestegg.onData` (called after any change), plus `el`, `svg`, `money`,
`moneyText` and `parseMoney` helpers and `--series-1` to `--series-8` chart colors. See
[kit.js](../crates/nestegg-server/web/kit.js). Pages have no network access, so scripts and styles
must be files in the plugin folder or the kit.

## Layouts

`~/.config/nestegg/layouts/main.json` arranges plugin pages into the app's pages:

```json
{ "title": "Nestegg",
  "pages": [{ "id": "accounts", "title": "Accounts", "columns": "280px 1fr",
              "regions": [{ "plugin": "accounts-sidebar" }, { "plugin": "register" }] }] }
```

Each region is a plugin's page in a sandboxed iframe. Editing a plugin or the layout reloads the
app; a broken layout keeps the last good one and shows the error.

## Interfaces

Interfaces let plugins work together without knowing each other. A plugin declares
`"provides": {"suggestions": "<one of its views>"}`, and a plugin that reads them declares
`"uses": {"suggestions": ["transaction_id", "category_id", ...]}`. The host builds `i_suggestions`:
every provider's rows combined, with a `source` column naming the plugin. It exists, empty, even
when nothing provides it, and a provider missing a needed column is reported and left out. The
built-in classifier provides `suggestions` and the review queue uses it, so another classifier can
be added alongside.

## Checking your work

`nestegg check` loads every plugin and the layout and reports problems, and
`nestegg screenshot <page>` shows how a page looks. `nestegg guide` has the full reference,
generated from your install; a coding agent can do all of this for you (see
[Customize it with a coding agent](agents.md)).
