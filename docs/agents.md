# Customize it with a coding agent

Everything you see in Nestegg is a plugin or a layout, so a coding agent such as Claude Code or
Codex can change it for you: "add a page with our spending by category", "make the budget show
last year beside this year", "suggest categories from the payee's first word".

## Set it up

Install the [command line](install.md#the-command-line), then the skill that teaches agents to use it:

```sh
nestegg skill install    # into ~/.claude/skills/nestegg and ~/.agents/skills/nestegg
```

Then ask Claude Code or Codex from any folder.

## How the agent works

The skill teaches the agent to:

1. Read `nestegg guide`, which is generated from your install: where your files are, every action
   with an example, every view with its columns, the installed plugins with their commands, and
   how to write plugins, pages and layouts.
2. Preview changes to your book with `--dry-run`, including what plugins would do in reaction.
3. Group its changes, so one `nestegg undo --undo-group <id>` reverts everything it did for you.
4. Run `nestegg check` after editing plugins or layouts. It reports plugins that fail to load, bad
   layouts, script errors, and errors pages hit in the app.
5. Look at the pages it changed with `nestegg screenshot`, in light and dark.
6. Tell you which files it changed. File changes aren't in the undo log.

The app also writes the guide to `~/.config/nestegg/AGENTS.md`, with a `CLAUDE.md` that includes
it, for agents started in that folder. A run with `NESTEGG_BOOK` or `--book` leaves that guide as it
is, so it keeps naming your usual book. When every run names its book, that folder gets no guide, and
one that is already there is no longer refreshed.

## Screenshots

`nestegg screenshot <page>` renders a page with a browser you already have (Chrome, Chromium or
Edge; `NESTEGG_BROWSER` picks one). Steps (`--click`, `--state`, `--steps`) capture the page after
clicks and form entries, on a temporary copy of the book. Under WSL, install Chromium inside WSL;
a Playwright download in `~/.cache/ms-playwright` also works.

## Sources

The guide's fixed text is [guide.md](../crates/nestegg-server/guide.md) and the skill is
[SKILL.md](../crates/nestegg-cli/skills/nestegg/SKILL.md). To write plugins yourself, see
[Writing a plugin](plugins.md).
