# Contributing

Thanks for helping. Bug reports, compatibility results and pull requests are all welcome.
Everyone taking part follows the [code of conduct](CODE_OF_CONDUCT.md).

## Reporting a bug

Include your macOS version, the output of `pinpane doctor`, the command you ran, and the end of
the background process log (`pinpane doctor` prints its path). For apps or browsers that misbehave,
say which app and version.

## Building from source

Needs macOS 14+, Rust (stable) and a code-signing certificate (a free Apple Development one is
fine; see [docs/development.md](docs/development.md#signing-identity)).

```bash
scripts/bundle-macos.sh                       # builds and signs target/macos/Pinpane.app
ln -sf "$PWD/target/macos/Pinpane.app/Contents/MacOS/pinpane" ~/.local/bin/pinpane
pinpane doctor
pinpane stop                                  # after each rebuild: the old background process keeps running
```

Always run Pinpane from the app bundle, never with `cargo run`: macOS gives Screen Recording
permission to the app, and a bare binary doesn't get it.

## Before a pull request

```bash
cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
```

CI runs the same checks. Keep changes small and focused, add a test for new logic, and add a line
to [CHANGELOG.md](CHANGELOG.md) under Unreleased.

## Where things are

- `crates/pinpane-core`: platform types and the macOS backend (capture, floating window, picker).
- `crates/pinpane-cli`: the `pinpane` command and its background process.
- [docs/development.md](docs/development.md): signing, logs, release builds.
- [docs/feasibility.md](docs/feasibility.md): experiments and platform facts behind the design.
- [docs/PROJECT_PLAN.md](docs/PROJECT_PLAN.md): the plan and current status.

By contributing, you agree that your work is dual-licensed under MIT or Apache-2.0, like the
project.
