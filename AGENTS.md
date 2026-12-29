# Nestegg

- **Checks**: `.nightshift/check` holds the command that runs the repository's checks, `scripts/check.sh`. They pass before a change is done. Run them as `ns check`: the hook that looks before a session finishes does not count a direct run of the script.
- **Real money**: never open, change or copy a person's own book or settings, not even to read them. They are in `~/.local/share/nestegg` and `~/.config/nestegg`, or where the person moved the book. Every `nestegg` command, and `cargo run` at the top of the repository, needs `NESTEGG_BOOK` and `NESTEGG_CONFIG` set to a scratch place: without them it uses the real book. `.claude/settings.json` sets them for Claude Code. The desktop app reads both too, and it and `nestegg serve` stay on the book that `NESTEGG_BOOK` names, whatever changes in the config folder, and refuse to move it. With both set the desktop app is safe to run; without `NESTEGG_BOOK` it opens the real book, so never run it, or anything built from `desktop/`, that way. Files, issues and pictures hold made-up figures only.
- **Built-in plugins**: a change to one in `crates/nestegg-plugins/plugins/` raises the `version` in its `manifest.json`, or an older Nestegg puts the old files back.
- **Coding standards**: `docs/CODING_STANDARDS.md`. Read it before you change code. Passing checks are not enough: also run what you changed, on the scratch book, and look at the result.
- **Project pages**: `docs/agents/` says what the repository is built with and how to run it.
- **What this is**: A household finance app that runs on your own computer: a desktop app, a local web server, a command line and an MCP server over one SQLite book, in which every page is a plugin.
- **What this is not**: A sync or cloud service, a phone app, a tax tool or a bill reminder. It never asks for a bank login. Turn such a request down and say so.
- **Titles**: the title of a commit is a Conventional Commit, `type(scope): subject`, and its change request has the same title.
- **Issues**: each change closes an issue, with the line `Closes #<number>` in its commit's body and at the end of its change request's. With no issue for the work, open one first. Only a release closes none.
- **One commit**: a change request holds exactly one commit. Amend it for a later change, and rebase onto the base branch instead of merging it in.
- **Deploy**: `docs/agents/deploy.md` says how the project is deployed, checked and rolled back. Never deploy or publish without the authorization it names.
- **Stages**: a change goes from intent to spec, plan, build, review and ship. Each stage has a skill, `ns-sdlc-<stage>`, and a small change can start at build. Load `ns-sdlc-ship` before you open or merge a change request (a pull request).
- **Owned files**: a change to a file with an owner in `CODEOWNERS` is not merged until that owner has approved it. An agent's review or comment under the owner's account is not that approval.
