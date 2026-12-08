<h1 align="center">
  <img src="docs/logo.svg" width="72" height="72" alt=""><br>
  Nestegg
</h1>

Nestegg is a household finance app that runs on your own computer. Import what your bank lets you
download, see where the money went, budget each month, and track savings goals and investments.
Your book stays in one file on your computer, with every change undoable. You can ask AI agents about
your money, and have an AI coding agent reshape the app to fit how your household works.

![The Budget page: last month's income against every spending category, saving and investing line, with budget and actual side by side](docs/assets/budget.png)

## Try it

Download the desktop app for Windows, macOS or Linux from the
[latest release](https://github.com/noahdgrant/nestegg/releases/latest) and open it. A welcome
walks you through your currency, your accounts and categories, and a first bank import, or moves
you over from GnuCash. The [install guide](docs/install.md) has every download and the command line.

## What it does

- **Imports bank CSVs**, skips what's already in your book, and suggests each transaction's
  category from your past choices for you to approve.
- **Budgets** with monthly targets for categories, groups and savings: a percent of income, an
  amount, or a range. Start from a plan such as 50/30/20 or make your own, and see the whole month
  at once: income against everything you spend, save and invest.
- **Shows your spending** by category or group, month by month, against the budget.
- **Tracks investments and goals**: what you've put into each TFSA, RRSP or other account, its
  growth, contribution room, and what to save each month to reach a goal on time.
- **Undoes anything**, including an import and everything that came with it, and backs up your
  book by itself.
- **Handles other currencies** for accounts that hold them, with totals in your book's currency.
- **Moves you from GnuCash**, checking every balance before it saves anything.
- **Works with AI agents.** Chat apps that support MCP, such as the Claude and ChatGPT desktop
  apps, can answer questions about your money and make changes you can undo. Claude has a
  ready-made plugin.
- **Changes to fit you.** Every page is a plugin, and a coding agent such as Claude Code or Codex
  can add or change them for you, taught by a guide Nestegg generates from your install.
- **Exports** to CSV, or to a journal that hledger and ledger-cli read.

### What it doesn't do

- **Connect to your bank.** You download CSV files from your bank and import them; Nestegg never
  sees your bank login.
- **Sync between computers or phones.** There's no mobile app and no cloud copy of your book.
- **Fetch prices.** Investment values are what you enter from your broker's statements.
- **Schedule transactions or remind you of bills**, or reconcile against statements.
- **Prepare taxes.**
- **Come signed.** The installers aren't signed yet, so Windows and macOS ask before the first run.

## How the parts fit together

```mermaid
flowchart LR
    A[Desktop app or browser] --> S[Nestegg]
    T[nestegg command line] --> S
    C[AI agents, through MCP] --> S
    S --> B[(Your book: one SQLite file)]
    P[Plugins: import, budget, pages...] <--> S
```

A small Rust core keeps the book: accounts, double-entry transactions, the undo log and read-only
views. Everything else is a plugin, sandboxed JavaScript that can only read the book and change it
through the core's checked actions. The pages you see are plugins too.

## Where to start

| You want to | Start here |
| --- | --- |
| Install Nestegg | [Install guide](docs/install.md) |
| Learn the app, back up your book or choose where it's kept | [Using Nestegg](docs/using.md) |
| Bring your GnuCash book | [Moving from GnuCash](docs/gnucash.md) |
| Ask an AI agent about your money | [Ask AI agents about your money](docs/ai.md) |
| Have a coding agent change the app | [Customize it with a coding agent](docs/agents.md) |
| Script Nestegg from a terminal | [The command line](docs/command-line.md) |
| Write a plugin yourself | [Writing a plugin](docs/plugins.md) |
| Help build Nestegg | [Contributing](CONTRIBUTING.md) |

<details>
<summary>More of the app</summary>

![The Accounts page: account balances on the left, and Chequing's transactions with their categories](docs/assets/accounts.png)

![The Spending page: a stacked bar chart of spending by group for each month, with the budget marked, and a table of the amounts](docs/assets/spending.png)

![The Import and review page: three imported card transactions waiting for a category, one with a suggestion](docs/assets/review.png)

![The Investments page: a TFSA's worth, what was put in, its growth, and its value over time](docs/assets/investments.png)

![The Goals page: a summer trip goal with what's set aside and what to save this month](docs/assets/goals.png)

The pictures use made-up data from [docs/demo/make_demo.py](docs/demo/make_demo.py).

</details>

## What is in this repository

| Part | Language | Folder |
| --- | --- | --- |
| Core: the book, actions, undo, import staging, views | Rust | `crates/nestegg-core` |
| Plugin host: the QuickJS sandbox, permissions and events | Rust | `crates/nestegg-plugins` |
| Built-in plugins and the pages they draw | JavaScript | `crates/nestegg-plugins/plugins` |
| Local web server, the app shell and UI kit, the agent guides | Rust, JavaScript | `crates/nestegg-server` |
| The `nestegg` command line, including `serve` and the `mcp` server | Rust | `crates/nestegg-cli` |
| The agent skill | Markdown | `crates/nestegg-cli/skills/nestegg` |
| GnuCash import | Rust | `crates/nestegg-gnucash` |
| Desktop app | Rust (Tauri) | `desktop` |
| Claude plugin packaging | Shell | `packaging/claude-plugin` |
| Guides, pictures and the demo data | Markdown, Python | `docs` |

## License

[MIT](LICENSE)
