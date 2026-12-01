# Contributing to Producer

Thanks for being here. Producer is early and moving fast — small, focused
PRs land quickest.

## Apple Silicon studio

Use Rust, Xcode Command Line Tools, and GitHub CLI. Run `make setup`, `make check`, then `make dev`. The [native packaging guide](docs/MACOS-BUILDS.md#rune-apple-silicon-candidate) covers the complete app bundle.

## Intel Mac, Windows and Linux

Check out [maintenance/tauri-0.4](https://github.com/Boomin-Ai/Producer/tree/maintenance/tauri-0.4) to develop and package the Tauri desktop for these platforms. Follow the build instructions on that branch.

## Web guest and Worker

Run `npm ci` at the repository root, then `npm ci --prefix server`. Run `npm --prefix server run guest:build` to build the guest, and `npm --prefix server test` to exercise the Worker and guest contracts.

## Where help is wanted

The platform senders are the heart of the roadmap — each one (YouTube, X,
TikTok, …) is a well-scoped module behind a common publish-job interface.
Check issues labeled `good first issue` and `platform-sender`.

## Contributor License Agreement

Producer is AGPL-3.0 with an open-core model. To keep that model workable
(including letting Boomin reuse contributions in its hosted products), all
contributors sign a lightweight CLA once, on their first PR — automated by
a bot, takes a minute. Your code stays yours and stays credited to you.

## Ground rules

- One change per PR; describe the user-visible effect in the first line.
- No secrets in code, config, or tests — ever. CI greps for it.
- Match the style of the file you're editing.
