# Pinpane

Pin a live view of any window on top of your desktop, like Android's floating windows, for macOS and Windows. Driven from the command line, written in Rust, and entirely local: no telemetry, no cloud.

> **Status: early prototype.** On macOS 14+ it can list windows and float a live view of one. See [docs/PROJECT_PLAN.md](docs/PROJECT_PLAN.md) for the plan.

## Try it (macOS 14+)

```bash
scripts/bundle-macos.sh --run               # list windows and their IDs
scripts/bundle-macos.sh --run float <ID>    # float a live view of a window; close it to quit
scripts/bundle-macos.sh --run capture <ID>  # capture only, print FPS / CPU / memory
```

The first run asks for Screen Recording permission for **Pinpane**. Setup and troubleshooting: [docs/development.md](docs/development.md).

## License

MIT OR Apache-2.0
