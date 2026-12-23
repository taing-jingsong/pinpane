# Pinpane

Pin a live view of any window on top of your desktop, like Android's floating windows, for macOS and Windows. Driven from the command line, written in Rust, and entirely local: no telemetry, no cloud.

> **Status: early prototype, not usable yet.** Only window discovery on macOS exists. See [docs/PROJECT_PLAN.md](docs/PROJECT_PLAN.md) for the plan.

## Try the window lister (macOS 14+)

```bash
cargo run --bin pinpane-detect
```

It needs Screen Recording permission for the app you run it from (e.g. Terminal or iTerm): System Settings → Privacy & Security → Screen & System Audio Recording.

## License

MIT OR Apache-2.0
