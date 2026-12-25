# Stack

What the repository is built with. Read by `ns-design-doc`.

- **Language**: Rust, stable, edition 2024. One workspace in `crates/`, and a second one in `desktop/`.
- **The book**: SQLite.
- **Pages**: plugins of HTML and JavaScript with no build step, in `crates/nestegg-plugins/plugins/`, compiled into the binary.
- **Desktop app**: Tauri, in `desktop/`.
- **Releases**: release-please and GitHub Actions.

| Crate | Holds |
| --- | --- |
| `nestegg-core` | The book: its schema, actions, undo, import and export |
| `nestegg-plugins` | Loads and runs plugins, and holds the built-in ones |
| `nestegg-gnucash` | Reads a GnuCash book |
| `nestegg-server` | The local server, settings, backups, screenshots and the generated guide |
| `nestegg-cli` | The `nestegg` command, and MCP |

`docs/plugins.md` says how a plugin is written.
