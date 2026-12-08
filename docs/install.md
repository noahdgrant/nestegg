# Install Nestegg

Nestegg comes two ways, and they share one book and one set of settings, so you can use both:

- **The desktop app**, for most people. It opens like any other app.
- **The `nestegg` command line**, for scripts, coding agents and people who like a terminal. It can
  also run the app in your browser with `nestegg serve`.

## The desktop app

Download the installer for your computer from the
[latest release](https://github.com/noahdgrant/nestegg/releases/latest) and open it.

| Computer | Installer |
| --- | --- |
| Windows | `Nestegg_<version>_x64-setup.exe` or `Nestegg_<version>_x64_en-US.msi` |
| Mac with Apple silicon | `Nestegg_<version>_aarch64.dmg` |
| Mac with an Intel chip | `Nestegg_<version>_x64.dmg` |
| Linux (x86-64) | `Nestegg_<version>_amd64.deb`, `Nestegg-<version>-1.x86_64.rpm` or `Nestegg_<version>_amd64.AppImage` |
| Linux (ARM64) | `Nestegg_<version>_arm64.deb`, `Nestegg-<version>-1.aarch64.rpm` or `Nestegg_<version>_aarch64.AppImage` |

The installers aren't signed, so your computer asks before the first run:

- **Windows:** SmartScreen may warn. Choose More info > Run anyway.
- **Mac:** open the app the first time with right-click (or Control-click) > Open, and confirm. If
  macOS says the app is damaged, run `xattr -dr com.apple.quarantine /Applications/Nestegg.app` once.

Each installer has a `.sha256` file to check it against.

## The command line

Download the archive for your computer from the
[latest release](https://github.com/noahdgrant/nestegg/releases/latest), unpack it, and put
`nestegg` (`nestegg.exe` on Windows) somewhere on your `PATH`:

| Computer | Archive |
| --- | --- |
| Windows | `nestegg-<version>-x86_64-pc-windows-msvc.zip` |
| Mac with Apple silicon | `nestegg-<version>-aarch64-apple-darwin.tar.gz` |
| Mac with an Intel chip | `nestegg-<version>-x86_64-apple-darwin.tar.gz` |
| Linux (x86-64) | `nestegg-<version>-x86_64-unknown-linux-gnu.tar.gz` |
| Linux (ARM64) | `nestegg-<version>-aarch64-unknown-linux-gnu.tar.gz` |

```sh
tar xzf nestegg-*.tar.gz
sudo mv nestegg-*/nestegg /usr/local/bin/    # or ~/.local/bin
nestegg --version
```

The binaries aren't signed either. On a Mac, clear the quarantine flag once with
`xattr -d com.apple.quarantine /usr/local/bin/nestegg`; on Windows, SmartScreen may warn. Each
archive has a `.sha256` file.

With a Rust toolchain you can install from crates.io instead:

```sh
cargo install nestegg --locked
```

`nestegg screenshot` uses a browser you already have (Chrome, Chromium or Edge). Everything else
needs nothing besides the binary.

## From source

```sh
git clone https://github.com/noahdgrant/nestegg
cd nestegg
cargo install --locked --path crates/nestegg-cli    # the command line
```

For the desktop app, install [Tauri's prerequisites](https://v2.tauri.app/start/prerequisites/)
and run `cargo tauri build` in `desktop/`.

## First run

The first time Nestegg opens a new book, a welcome walks you through one of three starts:

- **Start fresh:** your currency, then your bank accounts and spending categories from a starter
  list, then importing a first bank CSV.
- **Move from GnuCash:** choose the file, see what it will bring over, and import it. One undo
  removes it. See [Moving from GnuCash](gnucash.md).
- **Look around first.**

Next: [Using Nestegg](using.md).
