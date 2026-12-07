---
name: nestegg
description: Use the Nestegg household finance app through its `nestegg` CLI. Use when the user asks about their Nestegg finances (accounts, transactions, imports, categories, budgets, spending), or asks to change how Nestegg looks or works (pages, charts, layouts, plugins), or reports something wrong in Nestegg.
---

# Nestegg

Nestegg keeps the user's household finances in a local book. The `nestegg` command is your only way into it. Every command prints JSON.

1. **Run `nestegg guide` first, every session.** It describes this install: file paths, every action with an example, every view with its columns, the installed plugins and their commands, how to write plugins and layouts, and recipes. Treat it as the reference for everything below. If `nestegg` is not found, tell the user that Nestegg is not installed or not on PATH, and stop.
2. **Read with `nestegg query "<SQL>"`** over the views the guide lists.
3. **Change data as one undoable group per request.** Pick one group id per user request, such as `agent-2026-12-06-groceries`, and pass `--actor agent --group <id>` to every command that changes data. Preview bulk or unfamiliar changes with `--dry-run` and show the user what will change before you apply it.
4. **Change the app by editing files** in the config folder's `plugins/` and `layouts/`, as the guide describes. The open app reloads by itself. After every edit, run `nestegg check` until it exits 0.
5. **Look at every page you created or changed** with `nestegg screenshot <page> --out <folder>`, then open the PNG files it lists (light and dark). Check phone size too (`--width 390 --height 844`). Also capture the states a person reaches by using the page (a legend item clicked, an account chosen, a form filled) with `--click`, `--state` or `--steps`, as the guide shows; these run on a copy of the book. Judge them as the user would: cut-off or overlapping content, missing labels, unreadable colors, empty areas. Fix what you see and its `page_errors`, and screenshot again until the page looks finished. If no browser is found, ask the user to open the page and describe it instead.
6. **Finish** by telling the user what changed: for data, the undo command `nestegg undo --undo-group <group>`; for files, which ones you created or changed (they are not in the undo log).
