# Contributing

Thanks for helping. Bug reports and ideas are welcome as
[issues](https://github.com/noahdgrant/nestegg/issues). Please never attach a real book, bank
export or screenshot with your own numbers; make a small example instead.

## Working on the code

You need a stable Rust toolchain. From a clone, `cargo run -q -- <command>` stands in for
`nestegg <command>`. Point it at a scratch book so your own is untouched:

```sh
export NESTEGG_BOOK=/tmp/dev.sqlite NESTEGG_CONFIG=/tmp/dev-config
cargo run -q -- serve
```

The built-in plugins are in `crates/nestegg-plugins/plugins/` and are built into the binary. When
you change one, raise the `version` in its `manifest.json`: installs update to the new files on
their next start, and the version stops an older Nestegg from putting the old ones back.

## Before you open a pull request

CI runs these on every push and pull request:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test
```

The desktop app (`desktop/`) has its own workspace; CI checks its formatting with
`cargo fmt --check --manifest-path desktop/Cargo.toml`.

## Commit messages

Commits and pull request titles follow [Conventional Commits](https://www.conventionalcommits.org/)
(`feat:`, `fix:`, `docs:`, `ci:` ...). release-please reads them to open a release pull request
with the next version and changelog, and merging that pull request tags the release and builds
the installers.

## The README's pictures

`python3 docs/demo/make_demo.py` builds a book of made-up data in a temporary folder and
screenshots the app into `docs/assets/`. Set `NESTEGG` to a binary other than the one on your
`PATH`, such as `target/debug/nestegg`.
