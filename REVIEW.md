# Review

What a review of a change here must know. Read by `ns-sdlc-review`, by the risk classifier that says whether a person must look at a change before it merges, and by Claude Code's `/code-review`.

## What this is

Nestegg is a household finance app. One person or household runs it on their own computer, as a desktop app, in a browser or from the command line, and all their money records are in one SQLite file, the book. Nobody hosts it. A change reaches people when they install a release, and Nestegg then updates its built-in plugins and the book's schema by itself.

## Where the risks are

- **The book**: anything that writes to it, moves it, restores it or upgrades its schema (`crates/nestegg-core`, and `backups.rs` and `location.rs` in `crates/nestegg-server`). A wrong amount that looks right is worse than a crash.
- **Money arithmetic**: amounts are whole numbers of a currency's smallest unit. Rounding, signs, other currencies and exchange rates go wrong quietly.
- **Imports**: a bank file imported twice, a duplicate missed, or a real transaction taken for a duplicate.
- **Undo**: every change can be undone, with all that plugins did in reaction to it.
- **What can reach the book**: the local server and its token, plugins, and AI agents over MCP. The server answers only this computer.
- **The release**: the workflows that build the installers and publish the crates.

## What is costly to fix

A damaged or lost book, a schema upgrade already run on people's books, a figure that was wrong for months, financial data that got out, and a published release: installers are downloaded, and a version on crates.io cannot be replaced. A change to what plugins, `nestegg` commands or MCP tools accept and return is costly too, for people's own plugins and scripts depend on it.

A page that looks wrong, a doc, a test, or a command that stops with an error is cheap: the next release fixes it.

## What failure means here

The person looks at a balance or a budget and it is wrong, or their records are gone.

A change fails here when it breaks something that works today, loses or leaks data, or cannot be undone.

## Evidence

Every finding names a file and a line, or the screenshot that shows it, and says what goes wrong there.

## What to skip

- Style, and anything else `.nightshift/check` already fails on.
- The contents of generated files, but not one that is stale or edited by hand.

## Nits

At most five, after everything else.
