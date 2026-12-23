# BatteryHub (provisional name)

A peripheral hub written in Rust: battery levels, RGB and, later, fans. The resident process is separate from the window, so it stays light in the background.

**Status:** phase 0, foundation. There is no usable release yet. See the [architecture and roadmap](docs/architecture.md).

> [BatteryHub by krisgfx9](https://github.com/krisgfx9/Wireless-Device-Battery-Monitor) already uses this name. Ours will change before the first release.

## Build

Requires Rust 1.92 or newer. Windows also needs the MSVC build tools and the Windows SDK. Linux dependencies are listed in [`ci.yml`](.github/workflows/ci.yml).

```
cargo build --release
```

- `hub-agent`: the resident process. On Windows it shows the tray icon.
- `hub-ui`: the window. The agent opens it from the tray.
- `hub-cli`: diagnostics. Run it without arguments to see the commands.

## License

[GPL-3.0](LICENSE). Parts were ported from other projects; see [`NOTICE`](NOTICE).
