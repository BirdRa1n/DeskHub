# Architecture and roadmap

## Context

The goal is a single desktop app that monitors the battery of mice, keyboards, headsets and controllers, and controls RGB and fans. It must stay in the background with little RAM and CPU, and have an excellent design. The references are SignalRGB, OpenRGB and Wireless-Device-Battery-Monitor. The code is new, written in Rust.

**Decisions**
- GPL-3.0 license, which allows porting drivers from the references.
- GPUI (Zed) for the interface, preceded by a dedicated design session with at least 5 sketches.
- v0.1 = battery + USB/Bluetooth RGB, without administrator rights. Fans and RAM come later.
- Windows first. Linux and macOS build and run tests in CI from the start.
- Code, documents, commits and branches are in English.

**Name:** the reference project is now also called "BatteryHub". Ours must change before the first public release. Crates use the neutral `hub-` prefix, and the app's name, ID and folders live only in `hub-core/src/branding.rs`.

## What we learned from the references

| Project | How it integrates devices | Use here |
|---|---|---|
| Wireless-Device-Battery-Monitor (C++, GPL-3.0) | Enumerates HID collections and runs an ordered chain of drivers. Each one filters by VID/PID/interface/usage page and "claims" the device. Fallbacks: HeadsetControl, Bluetooth, XInput. More than 100 drivers, with per-protocol tests | Base for the battery drivers. Port the tests too |
| OpenRGB (C++, GPL-2.0-or-later) | Detectors registered by HID, I2C/SMBus, PCI (GPU) and serial. Each controller exposes modes, zones and LEDs. SMBus on Windows goes through PawnIO, as admin; NVIDIA GPUs through NvAPI | Base for the RGB model and controllers. Its SDK server (port 6742) can act as a bridge |
| SignalRGB (closed app, JS plugins) | One JS file per device: `Initialize`, `Render` per frame, `Shutdown`; a `ConflictingProcesses` list | **Concepts only.** We found no license in the plugin repository, so nothing is copied |
| LibreHardwareMonitor (C#, MPL-2.0) | Super I/O and sensors through PawnIO | Reference for fans (phase 3) |
| PawnIO (GPL-2.0 with exception) and Modules (LGPL-2.1) | Kernel driver with signed modules | Phase 3; the user installs the official driver |

Lessons from the battery monitor that became rules:
- Never send commands to bootloaders or to devices on the `NeverProbe` list (`autodetect_policy.h`).
- Back off progressively when a device does not answer: queries can wake it and drain its battery.
- Keep the last value while it sleeps; tell "asleep", "off" and "error" apart.
- Retry readings 3/7/15 s after startup and 3/5/10/15 s after a resume or a connection (`refresh_policy.h`).

## Test hardware (development PC)

| Device | ID | Status in the references |
|---|---|---|
| Keyboard, cable and receiver | 3151:4015 / 3151:4011 | Battery on the receiver: `rongyuan.cpp`. RGB: `RoyuanKeyboardController`. PID 4015 is shared by the Attack Shark K86 **and** the Akko 5075B Plus: confirm the model before writing |
| Attack Shark X6 / R1 mouse | 1D57:FA60 | Battery: Xenta in `misc_mice.cpp`, listen only. The model is byte 1 of the frame. No RGB found |
| DualShock 4 (Bluetooth) | 054C:05C4 | Battery: `playstation.cpp`. LED: `SonyGamepadController` |
| ASRock B550M Legendary motherboard | 26CE:01A2 | USB RGB: `ASRockPolychromeUSBController`. Fans: model not found in LibreHardwareMonitor |
| Fuxi-H7 headset | 040B:0897 | Not found in the drivers we checked; needs a capture |
| Rise Mode temperature display | AA88:8666 | Not found in OpenRGB. Rise Mode's own program opens it with exclusive access |
| ASUS RTX 5070 | 1043:8A1C | Subsystem missing from OpenRGB's `pci_ids.h`. Do not write over I2C until it is identified |

OpenRGB, SignalRGB and PawnIO are installed. Close SignalRGB and OpenRGB during RGB tests: they compete for the same devices.

## Architecture

```
hub-ui (GPUI, only while open) ────┐
hub-cli ───────────────────────────┤ versioned local IPC
                                   ▼
hub-agent (always on, no admin): tray, HID/BT, battery, RGB engine, profiles
                                   │ restricted IPC (phase 3)
                                   ▼
hub-helper (optional privileged service): SMBus, Super I/O, fans
```

This split is what keeps usage low: closing the window ends the whole graphical process. PawnIO requires administrator rights, so only the optional helper is privileged.

**Targets** (see the [measurements](measurements.md) for what is proven)

| Scenario | Private RAM | CPU |
|---|---|---|
| Agent idle | up to 15 MB | below 0.1% |
| Agent with an RGB effect at 30 fps | up to 25 MB | below 1% |
| Window open | up to 150 MB | near 0% without animation |

### Workspace

```
crates/
  hub-core/       types, traits, reading policies, branding
  hub-transport/  HID, Bluetooth, serial, hotplug (one backend per system)
  hub-drivers/    battery and RGB, one module per protocol family
  hub-engine/     effects, layout, profiles, scheduler (phase 2)
  hub-ipc/        messages and protocol version
  hub-agent/      resident process and tray
  hub-ui/         GPUI
  hub-cli/        diagnostics
  hub-helper/     phase 3
devices/          TOML tables: VID/PID to family, name, quirks (phase 1)
docs/protocols/   one file per protocol, with origin and commit
```

### Main contracts (`hub-core`)

These are the target; phase 0 implements only part of them.

- `Device`: stable identity, name, kind, connection and capabilities (`Battery`, `Rgb`, `Fan`, `Sensor`). A device can have several.
- `Driver`: `matches(&HidInfo)`, `probe()` and `open()`, in an ordered registry with claims.
- `BatteryReading`: percentage or band, charging/full, components (left/right/case), time and outcome (`Fresh`, `Cached`, `Asleep`, `Offline`, `Failed`).
- `RgbController`: zones (single, linear, matrix), LEDs, modes with flags and `write_frame()`, following OpenRGB's model.
- **Logical identity:** the cable and receiver of one keyboard become a single item. They merge automatically only with proven identity; otherwise the user joins them.

### Transport and libraries

- HID: the `hidapi` crate behind the `HidTransport` trait. The trait also allows a simulated transport in tests and our own Win32 backend if read-only or zero-access opens are missing.
- Bluetooth: Windows APIs through `windows`; `bluer` on Linux; `btleplug` for BLE.
- Tray: `tray-icon`, in the agent. History: SQLite. Settings: TOML.
- IPC: named pipe / Unix socket, reachable by the current user only, with no network port.
- UI: `gpui` 0.3 and `gpui-component` 1.1 (both Apache-2.0), with pinned versions. GPUI is still pre-1.0, so `hub-ui` holds no business logic.

**Limit found in `hidapi` (Windows):** it silently omits devices that another program opened with exclusive access. Phase 1 must enumerate presence through Windows itself and show "in use by another app".

### RGB engine

- Prefer firmware modes: send once and stop. Stream frames only for synchronized effects.
- Effects are computed on a virtual canvas and sampled at each LED's position, with a per-device fps limit, and sent only when the frame changes.
- Pause on lock screen or suspend. Initial effects: static, breathing, wave, rainbow, gradient, battery level.

### Hardware safety

- Write only to models present in the table. Unknown ones stay in read-only diagnostic mode.
- Never write to flash per frame; "save to device" is an explicit action.
- Detect SignalRGB, OpenRGB and vendor apps and warn, without ending processes.
- Fans: minimum speed, temperature limit, and a return to BIOS control if the helper fails, exits or loses sensors.
- The helper accepts only validated high-level operations, never arbitrary addresses.

## Phases

### Phase 0A: design (own session, in parallel with 0B)
At least 5 truly distinct visual directions, as navigable HTML. Each shows the same screens: dashboard, battery detail, RGB editor, device layout and tray popup, with this PC's real hardware and empty/asleep/error states, in light and dark. Use only what is feasible in GPUI.
**Done when:** a direction (or a mix) is chosen and turned into tokens and a component list in `docs/design/`.

### Phase 0B: foundation and technical proofs
1. Workspace, GPL-3.0 `LICENSE`, `NOTICE`, README and CI on the three systems (fmt, clippy, tests, `cargo-deny`).
2. Proofs: `hidapi` lists and reads this PC's devices; a GPUI window with measured RAM; an agent with a tray that opens and ends the UI.
3. Pin the reference commits used by the ports in `docs/protocols/`.

**Done when:** the measurements are recorded.

### Phase 1: battery
1. Transport, hotplug, driver registry, reading policies and simulated transport.
2. Drivers for the local hardware: Rongyuan, Xenta, PlayStation and generic Bluetooth.
3. Popular families: Logitech HID++, Razer, SteelSeries, Corsair, HyperX and Xbox/XInput.
4. Tray, per-device alerts, history, `hub-cli dump` and the UI in the chosen design.

### Phase 2: USB RGB, completing v0.1
1. RGB model, effects engine, profiles and layout.
2. Local controllers: DualShock 4, ASRock Polychrome USB, and Royuan once the model is confirmed.
3. Families: Razer, Logitech, Corsair, SteelSeries, HyperX and QMK.
4. Optional bridge as an OpenRGB SDK client, for devices not ported yet.
5. Per-user Windows installer and optional autostart.

### Phase 3: v0.2, fans and internal components
`hub-helper` with PawnIO; sensors and fan curves; RAM (ENE) and GPU RGB. Read-only first: identify this motherboard's Super I/O and validate the sensors before allowing writes.

### Phase 4: v0.3, Linux and macOS
- Linux: hidraw with udev rules, BlueZ, hwmon and i2c-dev, packages.
- macOS: IOKit HID, permissions, signing and notarization. Fans and internal RGB will be limited. Needs real machines to validate.

### Phase 5: ecosystem
More families on demand, guided captures for the Fuxi-H7 and the AA88 display, reactive effects (audio, screen), an OpenRGB SDK compatible server, and plugins.

## Verification

- **Automated:** `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` and `cargo deny check`, as parallel CI jobs.
- **Protocols:** every ported driver has tests with real frames from the references, including invalid, asleep and disconnected replies.
- **Hardware:** compare battery levels with the reference app or the vendor app; test disconnect, sleep, suspend and cable/receiver switches. For RGB, check color and zone per LED, and the restored state on exit.
- **Usage:** a script of about 1 minute measures the agent's private RAM and CPU on a release build. Before each release, a run of several hours looks for leaks.
- **UI:** open and close repeatedly, and confirm that the process ends and the agent keeps running.

## Risks

| Risk | Response |
|---|---|
| GPUI uses more RAM than wanted or breaks between versions | Measured in 0B, pinned versions, UI isolated in its own process |
| The same VID/PID on different models | Confirm through firmware identification; read-only when unsure |
| Hundreds of devices in scope | Port by protocol family; the OpenRGB bridge covers part of the rest |
| Drivers without hardware to test on | Mark as "experimental" until someone confirms |
