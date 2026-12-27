# Nestegg guide

The `nestegg` command generated this guide from this install. Run `nestegg guide` for the current version.

Nestegg is a household finance app. A small core keeps the book (accounts, transactions, an undo log). Plugins do everything else: the CSV parser, the category classifier, the import review queue and every page of the UI. Users customize Nestegg by asking you to change plugins and layouts.

## Paths

{{paths}}

## Rules

- Change the book only through `nestegg` commands. Opening the book file with sqlite3 or any other tool bypasses validation and the undo log.
- Amounts are whole numbers of the currency's smallest unit, called cents in column names (`amount_cents`). `-8743` is $87.43 out. Most currencies have two decimals; some have none (JPY: `1500` is ¥1,500) or three (KWD: `2500` is 2.500 KWD). `v_accounts.decimals` and `v_book.decimals` give the count, and `v_currencies` lists every currency that doesn't have two. Never divide by 100 yourself: format with the kit helpers below, which take the currency.
- Give every user request one group id and pass `--actor agent --group <id>` to each command that changes data. These flags are optional and go anywhere on the command line. `nestegg undo --undo-group <id>` then reverts the whole request, including what plugins did in reaction.
- `--dry-run` on `action`, `import` and `run` runs the request, and what plugins do in reaction, then rolls it all back and prints what would have happened. Use it before bulk changes and show the user.
- File changes (plugins, layouts) are not in the undo log. Tell the user which files you created or changed, so they can ask you to revert them.
- After editing anything under the config folder, run `nestegg check`. It loads every plugin and the layout, syntax-checks page scripts, lists errors pages hit in the app since their files last changed, and exits non-zero on any problem. The running app reloads plugins and layouts by itself.
- `nestegg check` can't see how a page looks; `nestegg screenshot <page>` can. Look at every page you create or change, in both themes, before you report back.
- Default plugins are copied into the config folder, and when Nestegg starts it updates the ones nobody edited to its newest version and adds new default pages to the layout. Editing a default plugin in place is safe and lasting: an edited plugin is never overwritten, but it stops getting Nestegg's updates. `nestegg update` lists the default plugins it kept and why. Replace one with Nestegg's version only when the user asks: `nestegg update --force <plugin>` backs up their copy first. A default plugin or page someone removed stays removed. `"auto_update_defaults": false` in `settings.json` in the config folder turns off the updates at startup.
- Nestegg backs up the book by itself: each time the app starts, once a day when commands run, and before upgrading a book's schema, keeping the newest `backups_kept` (`settings.json`, default 10). Before a large change past what undo can easily revert, take one with `nestegg backup` and tell the user its path. Restore only when the user asks; it replaces the whole book, so the app must be closed first.
- Money out of a bank account is negative in `v_transactions.amount_cents` (the bank account's side) and positive on expense accounts in `v_postings`. Income accounts are negative in `v_postings`: a $5,200 paycheque is `-520000` on Salary, so a month's income is `-SUM(value_cents)` over `account_kind = 'income'`. Uncategorized transactions sit in the expense account with `system_key = 'uncategorized'` in `v_accounts`.
- Currencies: the book has one (`v_book.currency`; the app's welcome asks the person for it when a new book first opens, and `book.set_currency` changes it only before the first transaction), and an account can hold another (`v_accounts.currency`). `amount_cents` is always in the account's currency; `value_cents` (in `v_postings` and `v_transactions`) is the same posting in the book's currency, and transactions balance on values. Total or compare money across accounts with `value_cents`, or `book_cents` for balances (`v_balances`, at the latest rate); show an account's own amounts with `nestegg.money(cents, currency)`. Rates are in whole units (`1 USD = 1.35 CAD`, `1 JPY = 0.0091 CAD`); Nestegg scales by the currencies' decimals when it converts. When a posting in another currency has no value, Nestegg uses the nearest rate in `v_rates` (from `price.set` and from transfers between currencies) and errors if there is none. Between a CAD and a USD account, give both sides: `category_amount_cents` in the simple form.

## Commands

| Command | Does |
| --- | --- |
| `nestegg guide` | This guide. |
| `nestegg query "<SQL>"` | Read-only SQL over the views below. |
| `nestegg balances` | Balance of every account. |
| `nestegg action <name> '<json>' [--dry-run]` | Apply a core action (below). Pass `-` as the JSON to read stdin. |
| `nestegg import <file> --account <id> [--mapping '<json>'] [--parser <plugin>] [--dry-run]` | Import a bank CSV. The mapping is needed only on an account's first import. |
| `nestegg run <plugin> <command> '<json>' [--dry-run]` | Run a plugin's command (listed under each plugin below). |
| `nestegg log [--limit N]` | Recent changes, newest first, with group ids. |
| `nestegg undo [--change <id> \| --undo-group <id>]` | Undo the last change's group, one change, or a group. |
| `nestegg backup [path]` / `nestegg backups` | Back up the book now (into the backups folder, or to a new file) / list kept backups. |
| `nestegg restore <file>` | Replace the book with a backup, after checking it and backing up the current book (its path is in the output). Only when the user asks, with the app closed. |
| `nestegg export --format csv\|ledger [-o file]` | Write the whole book out: CSV with one row per posting (amount in the account's currency, value in the book's), or a journal for hledger and ledger-cli with account types, exchange rates and other currencies at cost. |
| `nestegg plugins` / `nestegg check` | List plugins (each `on`, `off` or `failed`) / check plugins and layout load. |
| `nestegg plugins on <id>` / `off <id>` | Turn a plugin on or off (`disabled_plugins` in `settings.json`). Off means it doesn't load: no page, no reactions, no commands. People do this from the Plugins button in the app; turn one off only when the user asks, and say so if a plugin you're working on is off. |
| `nestegg screenshot [page] [--theme light\|dark\|both] [--width 1280 --height 800] [--state k=v] [--click TEXT] [--steps '<json>'] [--out DIR] [--wait MS]` | Render a layout page in a headless Chrome, Chromium or Edge and save PNGs (paths in the output; `--out` picks the folder, default `nestegg-screenshots` in the temp folder), with any script errors and any region whose content doesn't fit its frame. The app need not be running. Use `--width 390 --height 844` for a phone. `--wait` (default 1500) is how long the page gets to load. `--state` and `--click` can't be combined with `--steps`; put them in the steps. Steps: see Screenshots below. |
| `nestegg import-gnucash <file> [--dry-run]` | Import a GnuCash book (XML, compressed or not) into a new, empty book: accounts with their tree and currencies, transactions, cleared status, exchange rates. Checks every balance against GnuCash and saves nothing if one differs. One group, so one undo removes it. |
| `nestegg update [--force <plugin>]` | Install new default plugins, update default plugins nobody edited, add new default pages, and list the edited default plugins it kept. Also runs when Nestegg starts. |
| `nestegg serve` | Start the app at http://127.0.0.1:7420/. |
| `nestegg mcp` | Serve Nestegg to chat apps (the Claude desktop app, ChatGPT) over MCP on stdin and stdout, as the `agent` actor. The Claude plugin runs this. |

## Actions

The only way to change a book. Plugins may call the actions listed in their manifest's `permissions.actions`.

{{actions}}

## Views

What `nestegg query` and plugins can read. `v_*` views come from the core. Other views come from plugins, named `<plugin id with _>_<name>`. `i_<interface>` views combine every plugin that provides an interface, with a `source` column naming the plugin.

{{views}}

## Installed plugins

Read a plugin's `main.js` for what its commands take and return.

{{plugins}}

## Writing a plugin

A plugin is a folder in the config folder's `plugins/`, holding `manifest.json`, and `main.js` for logic and/or an HTML page for UI. Start from the installed plugin most like what you need; copying a plugin folder and changing its `id` is the fastest way to start.

```json
{
  "id": "spending-chart",
  "name": "Spending chart",
  "version": "0.1.0",
  "description": "Monthly spending by category.",
  "kinds": ["view"],
  "ui": "index.html",
  "permissions": { "actions": [] },
  "events": [],
  "views": {},
  "provides": {},
  "uses": {}
}
```

- `id`: lowercase letters, digits and `-`; must match nothing else installed.
- `kinds`: any of `parser`, `classifier`, `job`, `command`, `view`. Descriptive; the fields below decide what a plugin can do.
- `entry`: the logic file, default `main.js` when present. `ui`: the page placed in layouts.
- `permissions.actions`: core actions the plugin may call. Calls to anything else fail.
- `events`: any of `transaction.imported` (`{transaction_ids, account_id, batch_id}`), `transaction.changed` (`{transaction_id, kind}`, kind `created`, `updated` or `deleted`), `import.completed` (`{batch_id, account_id, created, skipped}`).
- `views`: `{"name": "SELECT ... FROM plugin_data WHERE plugin_id = '<id>' ..."}`. Publishes the plugin's documents as a view others can read. `plugin_data` columns: `plugin_id, collection, key, value_json`.
- `data_version`: a whole number, default 0. Raise it when a new version of `main.js` stores its documents differently, and write `plugin.migrate` (below) to upgrade data saved by older versions.
- `provides`: `{"<interface>": "<one of this plugin's view names>"}`. `uses`: `{"<interface>": ["column", ...]}`. Lets plugins cooperate without naming each other, e.g. `suggestions`.

`main.js` runs in a sandbox with no files, network or timers, 64 MB of memory and 5 seconds per call. It sets functions on `plugin` and calls `nestegg`:

| | |
| --- | --- |
| `plugin.parse(text, options)` | Parser: return rows `{date, amount_cents, payee, memo?, bank_id?}`. |
| `plugin.onEvent(name, payload)` | Called for each event listed in `events`. |
| `plugin.migrate(from, to)` | Upgrades the plugin's documents from data version `from` to `to` (the manifest's `data_version`); handle each step, e.g. `if (from < 2) {...}`. |
| `plugin.commands.<name> = (args) => result` | Run with `nestegg run <plugin> <name> '<json>'` or `nestegg.command` from the plugin's page. |
| `nestegg.query(sql)` | Rows from views only. Tables are refused. |
| `nestegg.action(name, args)` | A permitted core action. Returns its result. |
| `nestegg.db.get/put/delete(collection, key[, value])`, `nestegg.db.list(collection)` | The plugin's own JSON documents. Changes are undoable. |
| `nestegg.log(...)` | Shown in command output under `logs`. |

Everything a plugin does during one request shares that request's group, so one undo reverts it. An import and what plugins do in reaction to it are also saved together: if the import fails, nothing is saved. An error thrown by `plugin.onEvent` doesn't stop the import; it is reported under `plugin_errors`.

**Upgrading stored data.** When the plugin loads and its saved data is older than the manifest's `data_version`, Nestegg runs `plugin.migrate(from, to)` once, before anything else, as one undo group. Data from before the plugin had a `data_version` is version 0. If `migrate` throws, everything it changed is rolled back and the plugin doesn't load; the error shows in `nestegg check`. A new install with no data starts at `data_version` without migrating. Undoing a migration's group brings the old data back, and the next load upgrades it again. Collections starting with `_` are Nestegg's (`nestegg.db.get("_nestegg", "data_version")` reads the version); plugins can't write them.

## Plugin pages and the UI kit

A plugin with `"ui"` gets a page, shown in a sandboxed frame wherever a layout places it. Pages have no network access: load scripts, styles and images only from the plugin's own folder or the kit. When a page needs a library (a chart library, say), download the file yourself and save it into the plugin folder.

```html
<!doctype html>
<html>
  <head>
    <meta charset="utf-8" />
    <link rel="stylesheet" href="/kit/kit.css" />
  </head>
  <body>
    <div id="app"></div>
    <script src="/kit/kit.js"></script>
    <script src="chart.js"></script>
  </body>
</html>
```

In the page script, `await nestegg.ready`, then:

| | |
| --- | --- |
| `nestegg.query(sql)` | Promise of rows. |
| `nestegg.action(name, args)` | Permitted actions only, like `main.js`. |
| `nestegg.command(name, args)` | This plugin's own `main.js` commands. |
| `nestegg.importFile({account_id, file_name, text, mapping?, parser?})` | Needs `import.rows` permission. |
| `nestegg.state.get(key)`, `.set(key, value)`, `.on(key, fn)` | State shared by every region on the page, e.g. `account_id` set by the accounts sidebar. |
| `nestegg.onData(fn)` | Called after any change to the book, including changes from the CLI. Re-query here. |
| `nestegg.toast(message, kind?)` | `kind` `error` shows it in red. |
| `nestegg.el(tag, props, ...children)` | Build HTML elements. Props: `class`, `text`, `value`, `on<event>` listeners (`onclick`); anything else, `style` included, becomes an attribute. `true` sets a boolean attribute (`selected`, `checked`, `disabled`) and `false`, `null` or `undefined` leaves it out, so `el("option", {value: 6, selected: id === 6}, "Groceries")` works. |
| `nestegg.svg(tag, props, ...children)` | The same for SVG elements, for charts. |
| `nestegg.moneyText(cents, currency?)` | `"$1,234.56"` or `"−$12.00"` in the book's currency; pass an account's `currency` for amounts in another: `"USD 1,234.56"`, `"JPY 1,500"`. `nestegg.money(...)` is the same in a `<span class="amount">`, red when negative. `nestegg.currency()` is the book's code. |
| `nestegg.accountLabels(rows)` | Map from account id to a short label that tells same-named accounts apart (`"Interest › Chequing"`). Rows need `id` and `path` from `v_accounts`. Use it wherever accounts are listed or picked. |
| `nestegg.parseMoney(text, currency?)` | `"12.34"`, `"-12"`, `"(5.00)"` to cents (the currency's smallest unit; the book's currency if left out), or `null`. Pass the account's `currency` for an amount typed into an account in another. |
| `nestegg.amountText(cents, currency?)` | Plain text for an input's value: `"-1234.50"`, or `"1500"` for yen. |
| `nestegg.units(cents, currency?)` | The amount in whole units as a number (`1234.5`), for chart scales. `nestegg.decimals(currency?)` is the number of decimals. |
| `nestegg.sqlNumber(v)` | A number safe to put in SQL; throws otherwise. |

Uncaught errors in a page show as a message in the app and are listed by `nestegg check`.

`kit.css` provides light and dark themes through CSS variables (`--bg`, `--surface`, `--text`, `--muted`, `--accent`, `--accent-soft`, `--border`, `--negative`) and classes `card`, `btn` (`primary`, `ghost`, `small`), `table.data` (`td.num` right-aligns), `amount` (`amount neg` in red), `muted`, `chip`, `stack`, `row`, `pad`, `empty`, `scroll-x`. Use the variables in your own styles so pages follow the theme.

- `pad`: 16px padding, for the page's outer element. `stack`: 12px between its children, top to bottom. `row`: children side by side, centered, 8px apart, wrapping when narrow.
- `input`, `select` and `textarea` get the theme's border and padding. A bare `label` puts its text, small and muted, above the field inside it; `label.inline` puts it beside the field instead.
- `scroll-x`: wrap a wide `table.data` in `<div class="scroll-x">` so it scrolls sideways on a phone instead of overflowing its card.

For charts, `--series-1` to `--series-8` are category colors that stay distinguishable for color-blind readers. Give categories slots in a fixed order: with more than 8, the top 7 get slots 1–7 and the rest fold into "Other" in slot 8 and always add a legend or table, since some colors are low-contrast on the light background.

## Layouts

`layouts/main.json` in the config folder decides the pages in the app's top navigation and what each shows:

```json
{
  "title": "Nestegg",
  "pages": [
    { "id": "accounts", "title": "Accounts", "columns": "280px 1fr",
      "regions": [{ "plugin": "accounts-sidebar" }, { "plugin": "register" }] }
  ]
}
```

`columns` is a CSS grid-template-columns value; without it, regions share the width equally. Each region shows one plugin's `ui` page. A layout that fails to load leaves the last good one showing, with the error at the top of the app.

## Screenshots

`nestegg screenshot` runs against a temporary copy of the book, so steps that fill forms and click buttons never change the user's data. Steps run in order after the page loads; without a `shot` step, one shot is taken at the end.

```sh
nestegg screenshot accounts --state account_id=2           # the register for account 2
nestegg screenshot spending --click Rent                   # after clicking "Rent"
nestegg screenshot accounts --steps '[
  {"state": {"account_id": 2}},
  {"shot": "before"},
  {"fill": {"text": "New transaction", "value": "COFFEE"}},
  {"fill": {"text": "-12.34", "value": "-5.00"}},
  {"click": "Add", "plugin": "register"},
  {"shot": "after"}
]'
```

| Step | Does |
| --- | --- |
| `{"click": "Rent"}` / `{"click": {"selector": "#legend button"}}` | Click the element whose visible text is exactly that (the innermost one), else one whose `aria-label` (or a button's `title`) is that, or the first match of a CSS selector. Works on SVG. |
| `{"fill": {"text": "...", "value": "..."}}` | Set a field found by its label, placeholder or `aria-label` (or `selector`), and fire `input` and `change`. On a `<select>`, `value` is the option's `value`, not its text. |
| `{"state": {"account_id": 2}}` | Set shared page state, as a sidebar selection does. |
| `{"wait": 500}` | Wait, in milliseconds. Each click and fill already waits 400 ms. |
| `{"shot": "name"}` | Capture now, as `<page>-<name>-<theme>.png`. |

`click` and `fill` search every region. When the text matches in more than one region the step fails and names them; add `"plugin": "<id>"` to pick one. Steps reach pages through the kit, so pages must load `/kit/kit.js`. Use `--steps @file.json` for long scripts.

## Recipes

- **A chart.** Make a plugin with `kinds: ["view"]` and a `ui` page that queries a view and draws inline SVG with `nestegg.svg` and the `--series-*` colors. Add it to a page in the layout. Redraw in `nestegg.onData`. Spending by month and category:
  `SELECT substr(p.date, 1, 7) AS month, p.account_name AS category, a.system_key = 'uncategorized' AS uncategorized, SUM(p.value_cents) AS cents FROM v_postings p JOIN v_accounts a ON a.id = p.account_id WHERE p.account_kind = 'expense' GROUP BY 1, 2, 3 ORDER BY 1, 2`
  Size the chart in pixels from its container's width and a fixed height, and redraw on resize; an SVG scaled by `viewBox` to the frame's width blows up its text.
- **Spending against income, by month.** Income is negative in `v_postings`, and a category's spending usually includes the categories inside it:
  `WITH RECURSIVE cat(id) AS (SELECT 6 UNION SELECT a.id FROM v_accounts a JOIN cat ON a.parent_id = cat.id) SELECT substr(date, 1, 7) AS month, -SUM(CASE WHEN account_kind = 'income' THEN value_cents ELSE 0 END) AS income_cents, SUM(CASE WHEN account_id IN (SELECT id FROM cat) THEN value_cents ELSE 0 END) AS spent_cents FROM v_postings GROUP BY 1 ORDER BY 1`
  (`6` is the category's id.) The current month isn't over: label it ("so far") rather than comparing it as a full month.
- **Categorize transactions.** For imported transactions waiting for review, use `nestegg run import-review approve '{"items":[{"transaction_id":1,"category_id":3}, ...]}'`, which sets categories and clears them from the queue in one command. For anything else, `nestegg action transaction.set_category '{"id":..,"category_id":..}'`. Pass your group either way.
- **A new classifier.** Make a plugin that listens to `transaction.imported`, stores suggestions with `nestegg.db.put`, publishes them as a view and `provides` the `suggestions` interface with columns `transaction_id, category_id, category_name, confidence, reason`. The review queue picks the most confident suggestion across classifiers.
- **Budgets.** Use the budget plugin's commands listed above (`set_target`, `set_income`, `summary`, ...); never write its data directly. Targets go on spending categories, groups of them, or asset and liability accounts (saving, investing, paying down debt), and can be a range (`max`). Amounts per month and account are in `budget_amounts`, and pages or other plugins read them through `i_budget_amounts` (`month, category_id, amount_cents, max_cents`); join `v_accounts` for the kind. A percent target is of the month's income base: last month's income by default, or this month's, or a planned amount.
- **A budget plan** (a way of budgeting, like the Conscious Spending Plan). Make a plugin with only a `manifest.json`: a view returning one row per part of the plan, and `"provides": {"budget_plans": "<view>"}`. Columns: `plan_id` (the plugin id), `plan_name`, `description`, `credit` (whose method it is), `position`, `item` (the group's name), `side` (`spending` or `saving`), `min_percent`, `max_percent` (NULL unless a range), `min_cents`, `max_cents` (for a part that is an amount per month instead of a share of income; leave the percents NULL), `about`. Build the rows with `SELECT ... UNION ALL SELECT ...`. Copy `plugins/pay-yourself-first/manifest.json` in the config folder as a start. It shows on the Budget page under Plans; `nestegg run budget apply_plan '{"plan_id":"..."}'` applies it, and `assign` moves categories into its groups.
- **A custom plan** (just for this book, no plugin). `nestegg run budget save_plan '{"name":"Our plan","items":[{"item":"Fixed costs","side":"spending","kind":"percent","value":50,"max":60},{"item":"Car","side":"saving","kind":"fixed","value":25000}]}'` (fixed values are cents). It returns the new `plan_id`; pass it back to change the plan, or to `delete_plan`. The Budget page does the same with Make your own and Customize.
- **Transfers between the user's own accounts.** Importing both accounts' CSVs brings a transfer in twice (a card payment is in the chequing CSV and the card's). `transfer-matcher` merges the pairs on import; `nestegg run transfer-matcher find` lists pairs it would merge across the book and `match_all` merges them. For one pair by hand, `transaction.match_transfer` (never categorize both sides as the transfer, or it counts twice).
- **Moving from GnuCash.** Preview with `nestegg --book <new book> import-gnucash <file> --dry-run`, show the user the report (`skipped` and `notes` list what didn't come across), then run it without `--dry-run`. GnuCash's Imbalance account becomes Uncategorized.
- **Show account names.** Accounts form a tree (`parent_id`), and names repeat (two "Interest" accounts). Show `nestegg.accountLabels(rows)` labels, or `path`, rather than `name`.
- **Store settings or results.** Use `nestegg.db` in the plugin and publish a view if other plugins or pages need to read them.

## Troubleshooting

- A page shows an error card or an error message, or looks wrong: run `nestegg check` and `nestegg screenshot <page>`, and fix what they show.
- Content cut off at the bottom of a region: each region is a frame as tall as the window, and taller content scrolls inside it, so a screenshot shows only the top. Size charts to fit the frame (`100vh` is the frame's height) rather than scaling them with the width alone: draw the rest of the page first, then give the chart `innerHeight` minus the height of everything else (measure it with `getBoundingClientRect`), with a sensible minimum such as 200px. A table below a chart may scroll; the chart itself should be fully visible without scrolling.
- `nestegg screenshot` finds no browser: the user installs Chrome or Chromium, or sets `NESTEGG_BROWSER` to one. Under WSL it must be installed inside WSL.
- A command returns `plugin_errors`: the named plugin threw; its message says where. `logs` holds `nestegg.log` output.
- "has no permission for": add the action to the plugin's `permissions.actions`.
- "plugins may only read ... views": query a `v_*`, published or `i_*` view instead of a table.
- Something changed that shouldn't have: `nestegg log` shows recent changes and their groups; undo the group.
