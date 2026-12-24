# DeskHub

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/banner-dark.svg">
  <img src="docs/assets/banner-light.svg" alt="DeskHub: batteries, lights and fans of your desk, from one small process. A wave of light crosses a keyboard." width="100%">
</picture>

A peripheral hub written in Rust: battery levels, RGB and fans. The resident process is separate from the window, so it stays light in the background.

**Download:** the first beta for Windows 10 and 11 is on the [releases page](https://github.com/BirdRa1n/DeskHub/releases). It has no Windows code signature yet, so SmartScreen can warn about it.

**Status:** phase 3, fans. The window shows the battery and controls the lights of the devices listed in [`docs/protocols`](docs/protocols/README.md). It reads temperatures and fans on Windows; which fans it can control is in [`fans.md`](docs/protocols/fans.md). See the [architecture and roadmap](docs/architecture.md).

**Documentation:** [birdra1n.github.io/DeskHub](https://birdra1n.github.io/DeskHub/) is for users and contributors, with a [list of devices](https://birdra1n.github.io/DeskHub/devices.html) to search. Its source is the folder [`docs`](docs), which also opens without a network.

## Build

Requires Rust 1.92 or newer. Windows also needs the MSVC build tools (C++) and the Windows SDK. Linux dependencies are listed in [`ci.yml`](.github/workflows/ci.yml).

```
cargo build --release
```

- `hub-agent`: the resident process. On Windows it shows the tray icon and opens the window; `--background` starts without the window.
- `hub-ui`: the window. On Windows the agent opens it.
- `hub-usb-lights`: lights of about 1000 more USB devices, with the controllers of OpenRGB. Untested, so each device is turned on by hand. It runs only while one is on.
- `hub-helper`: optional service for the fans and for the lights of memory modules and graphics cards, turned on in the settings. Memory, the lights of some motherboards, motherboard fans and the processor temperature also need [PawnIO](https://pawnio.eu).
- `hub-cli`: diagnostics. Run it without arguments to see the commands.

### Windows installer

Requires [Inno Setup 6](https://jrsoftware.org/isinfo.php).

```powershell
powershell -ExecutionPolicy Bypass -File scripts\installer.ps1
```

The result is in `target\installer`. It has no Windows code signature, so SmartScreen can warn about it.

Published versions update themselves from the releases of this repository. See [releases and updates](docs/releases.md).

## License

[GPL-3.0](LICENSE). Parts were ported from other projects; see [`NOTICE`](NOTICE).
