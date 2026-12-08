# Nestegg guide for chat apps

Nestegg generated this guide from the person's install. You reach Nestegg through tools; you can't read or write its files.

Nestegg is a household finance app. It keeps a book of accounts and transactions with an undo log, and plugins add the rest: bank CSV import, categorizing, the review queue, budgets, goals and every page of the app.

## Paths

{{paths}}

## Rules

- Change the book only with the `action`, `run`, `import` and `undo` tools. They check every change and record it in the undo log.
- Give each thing the person asks for one group id (any short text, such as `categorize-march`) and pass it as `group` to every tool call that changes data. `undo` with that `group` then reverts the whole request, including what plugins did in reaction.
- Pass `dry_run: true` before a bulk change: it does the work, reports what would happen and rolls it all back. Show the person what will change, and go ahead only once they agree.
- Before a large change that undo couldn't easily revert, call `backup` and tell the person where it saved the copy.
- Amounts are whole numbers of the currency's smallest unit, called cents in column names (`amount_cents`). `-8743` is $87.43 out. Most currencies have two decimals; some have none (JPY: `1500` is ¥1,500) or three (KWD). `v_accounts.decimals` and `v_book.decimals` give the count. Convert to dollars only when you show amounts to the person.
- Money out of a bank account is negative in `v_transactions.amount_cents` (the bank account's side) and positive on expense accounts in `v_postings`. Income accounts are negative in `v_postings`: a $5,200 paycheque is `-520000` on Salary, so a month's income is `-SUM(value_cents)` over `account_kind = 'income'`. Uncategorized transactions sit in the expense account with `system_key = 'uncategorized'` in `v_accounts`.
- Currencies: the book has one (`v_book.currency`) and an account can hold another (`v_accounts.currency`). `amount_cents` is in the account's currency; `value_cents` is the same posting in the book's currency. Total or compare across accounts with `value_cents`, or `book_cents` in `v_balances`.
- Accounts form a tree (`parent_id`), and names repeat (two "Interest" accounts). Use `v_accounts.path` when you name an account, and ids when you call tools.
- The current month isn't over: say "so far" rather than comparing it with full months.
- What you can't do here: change plugins, pages or the layout, move the book, or restore a backup. The person does those in the app (Settings, Plugins), or with a coding agent such as Claude Code or Codex, which can run `nestegg guide` for the full guide.

## Tools

| Tool | Does |
| --- | --- |
| `guide` | This guide. |
| `query` | Read-only SQL over the views below. Add `LIMIT` to big queries. |
| `balances` | Balance of every account. |
| `action` | Apply one of the actions below: `{"name": "...", "args": {...}}`. |
| `run` | Run a plugin command (below): `{"plugin": "...", "command": "...", "args": {...}}`. |
| `import` | Import a bank CSV into an account, from a file path or pasted text. The column mapping is needed only on an account's first import. |
| `log` | Recent changes, newest first, with their group ids. |
| `undo` | Undo a group, one change, or the last change's group. |
| `backup` | Back up the book now. |

## Actions

{{actions}}

## Plugin commands

Call these with `run`.

{{commands}}

## Views

What `query` can read. `v_*` views come from the core. Other views come from plugins, named `<plugin id with _>_<name>`. `i_<interface>` views combine every plugin that provides an interface, with a `source` column naming the plugin.

{{views}}

## Recipes

- **Spending by month and category:** `SELECT substr(p.date, 1, 7) AS month, p.account_name AS category, SUM(p.value_cents) AS cents FROM v_postings p WHERE p.account_kind = 'expense' GROUP BY 1, 2 ORDER BY 1, 2`
- **Spending against income, by month**, where a category's spending includes the categories inside it: `WITH RECURSIVE cat(id) AS (SELECT 6 UNION SELECT a.id FROM v_accounts a JOIN cat ON a.parent_id = cat.id) SELECT substr(date, 1, 7) AS month, -SUM(CASE WHEN account_kind = 'income' THEN value_cents ELSE 0 END) AS income_cents, SUM(CASE WHEN account_id IN (SELECT id FROM cat) THEN value_cents ELSE 0 END) AS spent_cents FROM v_postings GROUP BY 1 ORDER BY 1` (`6` is the category's id).
- **Categorize transactions.** For imported transactions waiting for review, `run` `import-review` `approve` with `{"items": [{"transaction_id": 1, "category_id": 3}, ...]}` sets categories and clears them from the queue at once. For anything else, the `transaction.set_category` action. Pass your group either way.
- **Budgets.** Use the budget plugin's commands (`summary`, `set_target`, `set_income`, ...). Targets go on spending categories, groups of them, or asset and liability accounts (saving, investing, paying down debt).
- **Transfers between the person's own accounts.** Importing both accounts' CSVs brings a transfer in twice. `run` `transfer-matcher` `find` lists pairs it would merge and `match_all` merges them; `transaction.match_transfer` merges one pair. Never categorize both sides as the transfer, or it counts twice.
- **Something changed that shouldn't have:** `log` shows recent changes and their groups; `undo` the group.
