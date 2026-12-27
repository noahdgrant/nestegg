# Using Nestegg

Nestegg keeps your household's money in one **book**: your bank accounts, cards and loans, the
categories money comes from and goes to, and every transaction between them. This guide walks
through the app's pages and the things that keep your book safe.

## The pages

| Page | What it's for |
| --- | --- |
| **Accounts** | Every account with its balance, and the selected account's transactions. Add a transaction in a row at the top, change a category from its menu, and add accounts and categories from the sidebar. |
| **Import & review** | Import a bank's CSV export into an account, then approve each new transaction's category. Nestegg suggests categories from your past choices. |
| **Journal** | Every transaction with all its sides, filtered by account, month or text. Split a transaction across categories here, or record anything the simple form can't. |
| **Budget** | Monthly targets for categories, groups of them and the accounts you save into, and the whole month at a glance: income against everything you spend, save and invest. |
| **Spending** | Monthly spending by category or by group, against the budget. |
| **Investments** | What you've put into each TFSA, RRSP or other investment account, what it's worth, its growth and value over time, and TFSA, RRSP and FHSA contribution room. |
| **Goals** | What you're saving for, by when, how much is set aside, and what to save each month. Each month's amount becomes a saving target in the budget. |
| **Exchange rates** | Each other currency's latest rate and history. |

The **Plugins** button turns any of these off; **Settings** chooses where your book is kept.

## Importing from your bank

Nestegg reads the CSV files banks let you download. On **Import & review**, pick the account and
the file. The first import for an account asks which columns hold the date, the payee and the
amount; Nestegg remembers the answer. Transactions already in the book are skipped, using the
bank's id when the file has one, or else the date, amount, payee and position in the file.

New transactions wait in the review list with a suggested category. Approve them one at a time, or
all the confident ones at once.

An import is saved with everything plugins do with it, or not at all: when it fails, or the computer
stops in the middle, the book is as it was before, and you can import the file again. If only a plugin
fails, such as the one that suggests categories, the import is kept.

When both sides of a transfer come in (a card payment shows up in the chequing CSV and the card's),
Nestegg merges them into one transaction so it isn't counted twice.

## Budgeting

A target is a percent of income, a fixed amount, or a range, every month or for one month only.
Put targets on categories, on groups of them ("Home" holding Rent and Utilities), and on accounts
you save into or pay down. Percents are of last month's income, this month's, or an amount you plan.

Three plans give you a starting point: the Conscious Spending Plan (Ramit Sethi, *I Will Teach You
to Be Rich*), Pay Yourself First (David Chilton, *The Wealthy Barber*) and 50/30/20 (Elizabeth
Warren and Amelia Warren Tyagi, *All Your Worth*). Press Customize on one, or make your own.

A budget can cover only some accounts, such as a couple's joint ones, and count transfers to your
other accounts as a category, such as Fun money.

## Currencies

A book has one currency, which the welcome asks for. Any account can hold another. Amounts stay in
the account's currency, and each one also records its worth in the book's, so totals, budgets and
charts are in the book's currency. Rates come from transfers between currencies and from the
Exchange rates page.

## Undo and the change log

Every change is recorded with a way to reverse it. **Undo** in the app reverts the last change,
including anything plugins did because of it, so undoing an import removes the whole import.
`nestegg log` lists recent changes and `nestegg undo` reverts one change or a group of them.

## Backups

Nestegg copies your book each time the app starts, once a day when commands run, and before a
schema upgrade, keeping the newest 10. They're in a `backups` folder next to the book.

```sh
nestegg backup              # one now
nestegg backups             # list them
nestegg restore <file>      # replace the book with one; the current book is backed up first
```

Restore with the app closed. `"backups_kept"` in `settings.json` changes how many are kept; `0`
turns them off.

## Where your data lives

| What | Where |
| --- | --- |
| The book | `~/.local/share/nestegg/book.sqlite`, unless you choose another folder |
| Its backups | `backups/` next to the book |
| Settings, plugins and layouts | `~/.config/nestegg` |

`~` is your home folder (`C:\Users\<you>` on Windows). To keep the book somewhere else, use
**Settings** in the app or `nestegg location ~/Documents/Nestegg`. The book and its backups move
there; choosing a folder that already holds a book switches to that one. The app, the command line
and `nestegg serve` all follow the setting. `NESTEGG_BOOK` and `NESTEGG_CONFIG` override it for one
command, or for one run of the desktop app or `nestegg serve`. With `NESTEGG_BOOK` or `--book`, the
app and `nestegg serve` stay on that book: they neither follow the setting nor move the book. If
another Nestegg moves it, they save no more changes and say so; start them again on the new place. On
Windows the old file stays behind and keeps taking changes, which don't reach the moved book, so close
every other Nestegg before you move it. With only `NESTEGG_CONFIG`, they use the book that
folder's settings pick, or your usual book when they pick none, and can move it. The desktop app's
window title says when the book or the settings are not your usual ones. An empty variable is an
error.

### A book in a synced folder

Dropbox, OneDrive, Syncthing and the like copy whole files. They can't merge two copies of a book, so
a synced folder is safe only while one computer at a time uses the book:

- Close Nestegg, and any AI agent connected to it, on one computer. Wait until the sync has finished
  on both, then open Nestegg on the other. If both changed the book, the sync tool keeps one copy
  and puts the other aside as a "conflicted copy", or drops it. Nestegg can't bring the two together.
- Run the same version of Nestegg on every computer. After an update, start it once on each, with the
  book synced, before you go on. Versions up to 0.2.0 keep new changes in a second file,
  `book.sqlite-wal`, while the book is open, which a sync tool can copy without the book.
- After a crash or a power cut, start Nestegg once on that computer before you use the book on another.
  A change cut off halfway is put right then, from a file beside the book, `book.sqlite-journal`. If
  another copy takes the book's place before that, the file is applied to the wrong copy: changes in
  that copy can be lost without a message, and no backup of it is made.

If the sync tool replaces a book that is open, close Nestegg and start it again. Until then it saves
no more changes and says so, or, when the new copy was written into the same file, goes on with the
new copy. On Linux and macOS, a change or an import that was being saved at that moment is not
saved, and Nestegg says so.

When Nestegg finds a `book.sqlite-wal` from an older version beside a book it doesn't belong to, it
changes nothing and says what to do: close every Nestegg, check that `book.sqlite` is the copy you
want, move `book.sqlite-wal` to another folder, and start again. When the file does belong to the
book, as after a crash, its changes go into the book, and the book as it was before is kept in
`backups` as `book-<time>-before-recovery.sqlite`.

One case Nestegg can't always tell from a crash: an older copy of the same book, made by an older
version, put back beside its `book.sqlite-wal`. The changes in that file may then go into the copy
without a message. The copy as you put it there is the `before-recovery` one in `backups`, which
`nestegg restore` brings back. No copy is kept when `book.sqlite-wal` can be neither deleted nor
emptied, as while another program holds it.

## Export

```sh
nestegg export --format csv -o book.csv          # one row per posting
nestegg export --format ledger -o book.journal   # for hledger and ledger-cli
```

The ledger journal has account types, exchange rates and other currencies, and CI checks that
hledger loads it with the same balances.

## Updates to the built-in plugins

Everything on the pages above is a plugin, copied into `~/.config/nestegg/plugins` on first run.
When Nestegg starts it updates the ones nobody edited and adds new pages to the layout. An edited
plugin is kept as it is, and `nestegg update` lists them (`--force <plugin>` replaces one after
backing it up). A plugin or page you removed stays removed. `{"auto_update_defaults": false}` in
`settings.json` turns the updates off.

## Running it in a browser

`nestegg serve` runs the same app at http://127.0.0.1:7420/. It only answers your own computer,
and changes made from the command line show up in the open app within a second.
