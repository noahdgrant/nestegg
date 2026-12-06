# Nestegg guide

The `nestegg` command generated this guide from this install. Run `nestegg guide` for the current version.

Nestegg is a household finance app. A small core keeps the book (accounts, transactions, an undo log). Mods do everything else: the CSV parser, the category classifier, the import review queue and every page of the UI. Users customize Nestegg by asking you to change mods and layouts.

## Paths

{{paths}}

## Rules

- Change the book only through `nestegg` commands. Opening the book file with sqlite3 or any other tool bypasses validation and the undo log.
- Amounts are integer cents. `-8743` is $87.43 out.
- Give every user request one group id and pass `--actor agent --group <id>` to each command that changes data. These flags are optional and go anywhere on the command line. `nestegg undo --undo-group <id>` then reverts the whole request, including what mods did in reaction.
- `--dry-run` on `action`, `import` and `run` runs the request, and what mods do in reaction, then rolls it all back and prints what would have happened. Use it before bulk changes and show the user.
- File changes (mods, layouts) are not in the undo log. Tell the user which files you created or changed, so they can ask you to revert them.
- After editing anything under the config folder, run `nestegg check`. It loads every mod and the layout, syntax-checks page scripts, lists errors pages hit in the app since their files last changed, and exits non-zero on any problem. The running app reloads mods and layouts by itself.
- `nestegg check` can't see how a page looks; `nestegg screenshot <page>` can. Look at every page you create or change, in both themes, before you report back.
- Default mods are copied into the config folder, and when Nestegg starts it updates the ones nobody edited to its newest version and adds new default pages to the layout. Editing a default mod in place is safe and lasting: an edited mod is never overwritten, but it stops getting Nestegg's updates. `nestegg update` lists the default mods it kept and why. Replace one with Nestegg's version only when the user asks: `nestegg update --force <mod>` backs up their copy first. A default mod or page someone removed stays removed. `"auto_update_defaults": false` in `settings.json` in the config folder turns off the updates at startup.
- Money out of a bank account is negative in `v_transactions.amount_cents` (the bank account's side) and positive on expense accounts in `v_postings`. Uncategorized transactions sit in the expense account with `system_key = 'uncategorized'` in `v_accounts`.
- Currencies: the book has one (`v_book.currency`; the app asks the person for it when a new book first opens, and `book.set_currency` changes it only before the first transaction), and an account can hold another (`v_accounts.currency`). `amount_cents` is always in the account's currency; `value_cents` (in `v_postings` and `v_transactions`) is the same posting in the book's currency, and transactions balance on values. Total or compare money across accounts with `value_cents`, or `book_cents` for balances (`v_balances`, at the latest rate); show an account's own amounts with `nestegg.money(cents, currency)`. When a posting in another currency has no value, Nestegg uses the nearest rate in `v_rates` (from `price.set` and from transfers between currencies) and errors if there is none. Between a CAD and a USD account, give both sides: `category_amount_cents` in the simple form.

## Commands

| Command | Does |
| --- | --- |
| `nestegg guide` | This guide. |
| `nestegg query "<SQL>"` | Read-only SQL over the views below. |
| `nestegg balances` | Balance of every account. |
| `nestegg action <name> '<json>' [--dry-run]` | Apply a core action (below). Pass `-` as the JSON to read stdin. |
| `nestegg import <file> --account <id> [--mapping '<json>'] [--parser <mod>] [--dry-run]` | Import a bank CSV. The mapping is needed only on an account's first import. |
| `nestegg run <mod> <command> '<json>' [--dry-run]` | Run a mod's command (listed under each mod below). |
| `nestegg log [--limit N]` | Recent changes, newest first, with group ids. |
| `nestegg undo [--change <id> \| --undo-group <id>]` | Undo the last change's group, one change, or a group. |
| `nestegg mods` / `nestegg check` | List mods / check mods and layout load. |
| `nestegg screenshot [page] [--theme light\|dark\|both] [--width 1280 --height 800] [--state k=v] [--click TEXT] [--steps '<json>']` | Render a layout page in a headless Chrome, Chromium or Edge and save PNGs (paths in the output), with any script errors and any region whose content doesn't fit its frame. The app need not be running. Use `--width 390 --height 844` for a phone. Steps: see Screenshots below. |
| `nestegg import-gnucash <file> [--dry-run]` | Import a GnuCash book (XML, compressed or not) into a new, empty book: accounts with their tree and currencies, transactions, cleared status, exchange rates. Checks every balance against GnuCash and saves nothing if one differs. One group, so one undo removes it. |
| `nestegg update [--force <mod>]` | Install new default mods, update default mods nobody edited, add new default pages, and list the edited default mods it kept. Also runs when Nestegg starts. |
| `nestegg serve` | Start the app at http://127.0.0.1:7420/. |

## Actions

The only way to change a book. Mods may call the actions listed in their manifest's `permissions.actions`.

{{actions}}

## Views

What `nestegg query` and mods can read. `v_*` views come from the core. Other views come from mods, named `<mod id with _>_<name>`. `i_<interface>` views combine every mod that provides an interface, with a `source` column naming the mod.

{{views}}

## Installed mods

Read a mod's `main.js` for what its commands take and return.

{{mods}}

## Writing a mod

A mod is a folder in the config folder's `mods/`, holding `manifest.json`, and `main.js` for logic and/or an HTML page for UI. Start from the installed mod most like what you need; copying a mod folder and changing its `id` is the fastest way to start.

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
- `kinds`: any of `parser`, `classifier`, `job`, `command`, `view`. Descriptive; the fields below decide what a mod can do.
- `entry`: the logic file, default `main.js` when present. `ui`: the page placed in layouts.
- `permissions.actions`: core actions the mod may call. Calls to anything else fail.
- `events`: any of `transaction.imported` (`{transaction_ids, account_id, batch_id}`), `transaction.changed` (`{transaction_id, kind}`, kind `created`, `updated` or `deleted`), `import.completed` (`{batch_id, account_id, created, skipped}`).
- `views`: `{"name": "SELECT ... FROM mod_data WHERE mod_id = '<id>' ..."}`. Publishes the mod's documents as a view others can read. `mod_data` columns: `mod_id, collection, key, value_json`.
- `provides`: `{"<interface>": "<one of this mod's view names>"}`. `uses`: `{"<interface>": ["column", ...]}`. Lets mods cooperate without naming each other, e.g. `suggestions`.

`main.js` runs in a sandbox with no files, network or timers, 64 MB of memory and 5 seconds per call. It sets functions on `mod` and calls `nestegg`:

| | |
| --- | --- |
| `mod.parse(text, options)` | Parser: return rows `{date, amount_cents, payee, memo?, bank_id?}`. |
| `mod.onEvent(name, payload)` | Called for each event listed in `events`. |
| `mod.commands.<name> = (args) => result` | Run with `nestegg run <mod> <name> '<json>'` or `nestegg.command` from the mod's page. |
| `nestegg.query(sql)` | Rows from views only. Tables are refused. |
| `nestegg.action(name, args)` | A permitted core action. Returns its result. |
| `nestegg.db.get/put/delete(collection, key[, value])`, `nestegg.db.list(collection)` | The mod's own JSON documents. Changes are undoable. |
| `nestegg.log(...)` | Shown in command output under `logs`. |

Everything a mod does during one request shares that request's group, so one undo reverts it.

## Mod pages and the UI kit

A mod with `"ui"` gets a page, shown in a sandboxed frame wherever a layout places it. Pages have no network access: load scripts, styles and images only from the mod's own folder or the kit. When a page needs a library (a chart library, say), download the file yourself and save it into the mod folder.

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
| `nestegg.command(name, args)` | This mod's own `main.js` commands. |
| `nestegg.importFile({account_id, file_name, text, mapping?, parser?})` | Needs `import.rows` permission. |
| `nestegg.state.get(key)`, `.set(key, value)`, `.on(key, fn)` | State shared by every region on the page, e.g. `account_id` set by the accounts sidebar. |
| `nestegg.onData(fn)` | Called after any change to the book, including changes from the CLI. Re-query here. |
| `nestegg.toast(message, kind?)` | `kind` `error` shows it in red. |
| `nestegg.el(tag, props, ...children)` | Build HTML elements. Props: `class`, `text`, `value`, `on<event>` listeners (`onclick`); anything else, `style` included, becomes an attribute. |
| `nestegg.svg(tag, props, ...children)` | The same for SVG elements, for charts. |
| `nestegg.moneyText(cents, currency?)` | `"$1,234.56"` or `"−$12.00"` in the book's currency; pass an account's `currency` for amounts in another: `"USD 1,234.56"`. `nestegg.money(...)` is the same in a span. `nestegg.currency()` is the book's code. |
| `nestegg.accountLabels(rows)` | Map from account id to a short label that tells same-named accounts apart (`"Interest › Chequing"`). Rows need `id` and `path` from `v_accounts`. Use it wherever accounts are listed or picked. |
| `nestegg.money(cents)` | That text in a `<span class="amount">` (red when negative). |
| `nestegg.parseMoney(text)` | `"12.34"`, `"-12"`, `"(5.00)"` to cents, or `null`. |
| `nestegg.sqlNumber(v)` | A number safe to put in SQL; throws otherwise. |

Uncaught errors in a page show as a message in the app and are listed by `nestegg check`.

`kit.css` provides light and dark themes through CSS variables (`--bg`, `--surface`, `--text`, `--muted`, `--accent`, `--accent-soft`, `--border`, `--negative`) and classes `card`, `btn` (`primary`, `ghost`, `small`), `table.data` (`td.num` right-aligns), `amount` (`amount neg` in red), `muted`, `chip`, `stack`, `row`, `pad`, `empty`. Use the variables in your own styles so pages follow the theme.

For charts, `--series-1` to `--series-8` are category colors that stay distinguishable for color-blind readers. Give categories slots in a fixed order: with more than 8, the top 7 get slots 1–7 and the rest fold into "Other" in slot 8 and always add a legend or table, since some colors are low-contrast on the light background.

## Layouts

`layouts/main.json` in the config folder decides the pages in the app's top navigation and what each shows:

```json
{
  "title": "Nestegg",
  "pages": [
    { "id": "accounts", "title": "Accounts", "columns": "280px 1fr",
      "regions": [{ "mod": "accounts-sidebar" }, { "mod": "register" }] }
  ]
}
```

`columns` is a CSS grid-template-columns value; without it, regions share the width equally. Each region shows one mod's `ui` page. A layout that fails to load leaves the last good one showing, with the error at the top of the app.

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
  {"click": "Add", "mod": "register"},
  {"shot": "after"}
]'
```

| Step | Does |
| --- | --- |
| `{"click": "Rent"}` / `{"click": {"selector": "#legend button"}}` | Click the element whose visible text is exactly that (the innermost one), else one whose `aria-label` (or a button's `title`) is that, or the first match of a CSS selector. Works on SVG. |
| `{"fill": {"text": "...", "value": "..."}}` | Set a field found by its label, placeholder or `aria-label` (or `selector`), and fire `input` and `change`. |
| `{"state": {"account_id": 2}}` | Set shared page state, as a sidebar selection does. |
| `{"wait": 500}` | Wait, in milliseconds. Each click and fill already waits 400 ms. |
| `{"shot": "name"}` | Capture now, as `<page>-<name>-<theme>.png`. |

`click` and `fill` search every region. When the text matches in more than one region the step fails and names them; add `"mod": "<id>"` to pick one. Steps reach pages through the kit, so pages must load `/kit/kit.js`. Use `--steps @file.json` for long scripts.

## Recipes

- **A chart.** Make a mod with `kinds: ["view"]` and a `ui` page that queries a view and draws inline SVG with `nestegg.svg` and the `--series-*` colors. Add it to a page in the layout. Redraw in `nestegg.onData`. Spending by month and category:
  `SELECT substr(p.date, 1, 7) AS month, p.account_name AS category, a.system_key = 'uncategorized' AS uncategorized, SUM(p.value_cents) AS cents FROM v_postings p JOIN v_accounts a ON a.id = p.account_id WHERE p.account_kind = 'expense' GROUP BY 1, 2, 3 ORDER BY 1, 2`
  Size the chart in pixels from its container's width and a fixed height, and redraw on resize; an SVG scaled by `viewBox` to the frame's width blows up its text.
- **Categorize transactions.** For imported transactions waiting for review, use `nestegg run import-review approve '{"items":[{"transaction_id":1,"category_id":3}, ...]}'`, which sets categories and clears them from the queue in one command. For anything else, `nestegg action transaction.set_category '{"id":..,"category_id":..}'`. Pass your group either way.
- **A new classifier.** Make a mod that listens to `transaction.imported`, stores suggestions with `nestegg.db.put`, publishes them as a view and `provides` the `suggestions` interface with columns `transaction_id, category_id, category_name, confidence, reason`. The review queue picks the most confident suggestion across classifiers.
- **Budgets.** Use the budget mod's commands listed above (`set_target`, `set_income`, `summary`, ...); never write its data directly. Amounts per month and category are in `budget_amounts`, and pages or other mods read them through `i_budget_amounts` (`month, category_id, amount_cents`). A percent target is of the month's income base: last month's income by default, or this month's, or a planned amount.
- **Moving from GnuCash.** Preview with `nestegg --book <new book> import-gnucash <file> --dry-run`, show the user the report (`skipped` and `notes` list what didn't come across), then run it without `--dry-run`. GnuCash's Imbalance account becomes Uncategorized.
- **Show account names.** Accounts form a tree (`parent_id`), and names repeat (two "Interest" accounts). Show `nestegg.accountLabels(rows)` labels, or `path`, rather than `name`.
- **Store settings or results.** Use `nestegg.db` in the mod and publish a view if other mods or pages need to read them.

## Troubleshooting

- A page shows an error card or an error message, or looks wrong: run `nestegg check` and `nestegg screenshot <page>`, and fix what they show.
- Content cut off at the bottom of a region: each region is a frame as tall as the window, and taller content scrolls inside it, so a screenshot shows only the top. Size charts to fit the frame (`100vh` is the frame's height) rather than scaling them with the width alone.
- `nestegg screenshot` finds no browser: the user installs Chrome or Chromium, or sets `NESTEGG_BROWSER` to one. Under WSL it must be installed inside WSL.
- A command returns `mod_errors`: the named mod threw; its message says where. `logs` holds `nestegg.log` output.
- "has no permission for": add the action to the mod's `permissions.actions`.
- "mods may only read ... views": query a `v_*`, published or `i_*` view instead of a table.
- Something changed that shouldn't have: `nestegg log` shows recent changes and their groups; undo the group.
