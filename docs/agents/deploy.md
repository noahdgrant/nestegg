# Deploy

How the project is published, how to tell that it is healthy, and how to go back.

A session does not publish or roll back anything without the authorization this page names.

## Where it goes

| Channel | Who may authorize a release to it |
| --- | --- |
| GitHub releases: the binaries, the desktop installers and the Claude plugins | Noah Grant, never a session |
| crates.io: every crate of the workspace | Noah Grant, never a session |

## Deploy

Merging the release pull request, which release-please keeps open, is the release. `.github/workflows/release-please.yml` then makes the tag, builds and attaches the files, and publishes the crates. A session never merges that pull request, makes a tag, runs a release workflow by hand or runs `cargo publish`.

## Healthy

```sh
gh release view --json tagName,assets --jq '.tagName, .assets[].name'
```

It shows the new tag and the files for Linux, macOS and Windows, each with its `.sha256`. The run of the release-please workflow for that merge is green. Its publish job is green too when it has no token and publishes nothing, so look at crates.io itself:

```sh
cargo info nestegg --registry crates-io
```

It shows the new version.

## Roll back

There is no way back for what people installed, or for a version on crates.io: `cargo yank` only keeps new projects from picking it. A schema upgrade is not undone by an older version either; Nestegg backs the book up before one. So the fix is a new release, and what is checked beforehand is the pull request that brings the change in.
