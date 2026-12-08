# Ask AI agents about your money

AI chat apps that support MCP (the Model Context Protocol), such as the Claude and ChatGPT desktop
apps, can read your book and make changes for you through `nestegg mcp`:

- "How much did we spend on groceries this year?"
- "Categorize last month's imports."
- "Are we on budget this month?"

## Claude

Claude has a ready-made plugin, so it needs no command line.

1. Download `Nestegg_<version>_claude_plugin_macos.zip` or
   `Nestegg_<version>_claude_plugin_windows_x64.zip` from the
   [latest release](https://github.com/noahdgrant/nestegg/releases/latest).
2. In Claude, open Settings > Plugins > Upload a plugin, and choose the zip.
3. Start a new chat and ask away.

Updates aren't automatic: upload the new version's plugin when you update Nestegg.

## Other AI agents

Any app that runs local MCP servers, such as the ChatGPT desktop app, can use the `nestegg` command
line ([install it](install.md#the-command-line)): add a server whose command is `nestegg` with the
argument `mcp`. Coding agents such as Claude Code and Codex can do that too, or use the command line
directly: see [Customize it with a coding agent](agents.md).

## What to expect

- The agent uses the same book as the Nestegg app, which needn't be open.
- Its changes go through the same checks as yours, show up in the app, are recorded as made by
  `agent`, and can be undone from the app or by asking the agent.
- Before a bulk change the agent can preview it, and it's told to show you what will change first.
- **Anything the agent reads from your book is sent to its maker** (Anthropic for Claude, OpenAI
  for ChatGPT) as part of the chat.
- A chat app can read and change your money, but not Nestegg's pages or plugins. For that, use a
  coding agent: see [Customize it with a coding agent](agents.md).

## What the agent can do

`nestegg mcp` offers these tools:

| Tool | Does |
| --- | --- |
| `guide` | A guide to your book generated from your install: how amounts are stored, every action and plugin command, and every view with its columns. Its fixed text is [chat-guide.md](../crates/nestegg-server/chat-guide.md). |
| `query`, `balances` | Read your book with SQL, and every account's balance. |
| `action` | Change the book: accounts, transactions, categories, exchange rates. |
| `run` | Run a plugin's command, such as the budget summary or approving imports. |
| `import` | Import a bank CSV, from a file or pasted text. |
| `log`, `undo`, `backup` | Recent changes, undoing them, and backing up the book. |
