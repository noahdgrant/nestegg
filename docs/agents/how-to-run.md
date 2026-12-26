# How to run

How to run and verify the repository. Read by `ns-sdlc-verify`.

The checks are in `.nightshift/check`.

## Needs

Rust stable, with `rustfmt` and `clippy`. For all the tests, also `hledger` and one of Chrome, Chromium or Edge; without them two groups of tests are skipped. No account, key or `.env` file.

## A scratch book, always

Without these two variables every `nestegg` command uses the real book of whoever's computer it is. The desktop app reads them too. Run this in each new shell, before anything else:

```sh
mkdir -p /tmp/nestegg-dev
export NESTEGG_BOOK=/tmp/nestegg-dev/book.sqlite NESTEGG_CONFIG=/tmp/nestegg-dev/config
```

To start over, delete `/tmp/nestegg-dev`.

## Use it

From a new scratch book:

```sh
cargo run -q -- action account.create '{"name":"Chequing","kind":"asset"}'      # id 2
cargo run -q -- action account.create '{"name":"Groceries","kind":"expense"}'   # id 3
printf 'Date,Amount,Description\n2026-01-05,-87.43,Corner Shop\n' > /tmp/nestegg-dev/bank.csv
cargo run -q -- import /tmp/nestegg-dev/bank.csv --account 2 \
  --mapping '{"date":"Date","amount":"Amount","payee":"Description"}'
cargo run -q -- run import-review approve '{"transaction_id":1,"category_id":3}'
cargo run -q -- balances
```

`balances` shows Chequing at `-8743` and Groceries at `8743`, in cents.

## Start the app

```sh
NESTEGG_PORT=7421 cargo run -q -- serve
```

It is ready when it prints `Nestegg is running at http://127.0.0.1:7421/`. Port 7420, the default, may be in use by the person's own Nestegg. Stop it with Ctrl-C, or end the process you started, by its number.

## Look at a page

```sh
cargo run -q -- screenshot budget --out /tmp/nestegg-dev/shots
```

It saves the page in light and dark, and prints the errors its scripts hit. The app need not be running. After a change to a plugin or a layout, run `cargo run -q -- check` too.

## One test

```sh
cargo test -p nestegg-core --test import reimporting_overlapping_file
```

## The desktop app

`desktop/` is a workspace of its own, which the checks only test the formatting of. Its workflow builds it on a pull request that changes it.

It reads `NESTEGG_BOOK` and `NESTEGG_CONFIG` like the command line, and its window title says when the book or the settings are not the usual ones. Without them it opens the real book and may upgrade it, so set them first (see "A scratch book, always"):

```sh
cargo build --manifest-path desktop/Cargo.toml
desktop/target/debug/nestegg-desktop
```
