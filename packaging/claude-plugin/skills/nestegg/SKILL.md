---
name: nestegg
description: Use when the person asks about their household finances in Nestegg - spending, budgets, balances, accounts, transactions, categorizing or importing bank CSVs.
---

Use the Nestegg tools. Call `guide` first; it explains how amounts are stored and lists every
action, plugin command and view. Read with `query` and `balances`. Change data only with `action`,
`run`, `import` and `undo`, passing one `group` per request, and use `dry_run: true` first for bulk
changes and show the person what will change.
