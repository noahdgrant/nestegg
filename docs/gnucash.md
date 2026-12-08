# Moving from GnuCash

Nestegg reads GnuCash's XML book (the default format, compressed or not) into a new, empty book.
In the app, choose **Move from GnuCash** in the welcome. From the command line:

```sh
nestegg import-gnucash ~/HouseholdFinances.gnucash --dry-run   # check, save nothing
nestegg import-gnucash ~/HouseholdFinances.gnucash
```

## What comes across

- The account tree, with hidden accounts archived.
- Transactions and their cleared status.
- Accounts in other currencies, with their amounts and GnuCash's exchange rates.
- GnuCash's Imbalance account, as Uncategorized.

Every balance is checked against GnuCash, and if any differs nothing is saved. The import is one
change, so one undo removes it.

## What doesn't

Investments (stock and mutual fund accounts), scheduled transactions, budgets and business records.
The report lists what was skipped.

A GnuCash book saved as SQLite needs saving as XML first (File > Save As).
