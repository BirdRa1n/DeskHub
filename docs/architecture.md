# Architecture and roadmap

## Context

The goal is a single desktop app that monitors the battery of mice, keyboards, headsets and controllers, and controls RGB and fans. It must stay in the background with little RAM and CPU, and have an excellent design. The references are SignalRGB, OpenRGB and Wireless-Device-Battery-Monitor. The code is new, written in Rust.

**Decisions**
- GPL-3.0 license, which allows porting drivers from the references.
- GPUI (Zed) for the interface, preceded by a dedicated design session with at least 5 sketches.
- v0.1 = battery + USB/Bluetooth RGB, without administrator rights. Fans and RAM come later.
- Windows first. Linux and macOS build and run tests in CI from the start.
- Code, documents, commits and branches are in English.

**Name:** DeskHub, called BatteryHub until December 2026, a name that the reference project also uses. Other programs are called DeskHub too, among them a desk booking app. Crates use the neutral `hub-` prefix, and the app's name, ID and folders live only in `hub-core/src/branding.rs`.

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
| Keyboard, cable and receiver | 3151:4015 / 3151:4011 | Battery on the receiver: `rongyuan.cpp`. RGB: `RoyuanKeyboardController`. PID 4015 is shared by the Attack Shark K86 **and** the Akko 5075B Plus. The user confirmed that this one is a K86, and the driver tells them apart by product name |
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
hub-agent (always on, no admin): tray, HID/BT, battery, RGB engine, profiles, choices for fans
                                   ├─ hub-usb-lights (only when used): controllers of OpenRGB for USB
                                   │ four requests: parts, apply, fans and control
                                   ▼
hub-helper (optional privileged service): memory and graphics card lights; temperatures and fans
```

This split is what keeps usage low: closing the window ends the whole graphical process. PawnIO requires administrator rights, so only the optional helper is privileged.

**Targets** (see the [measurements](measurements.md) for what is proven)

| Scenario | Private RAM | CPU |
|---|---|---|
| Agent idle | up to 15 MB | below 0.1% |
| Agent with a moving RGB effect | up to 25 MB | below 1% |
| Window open | up to 150 MB | near 0% without animation |

### Workspace

```
crates/
  hub-core/       types, light effects, branding
  hub-transport/  HID, Bluetooth, serial, hotplug (one backend per system)
  hub-drivers/    battery and RGB, one module per protocol family
  hub-ipc/        messages and protocol version
  hub-wdbm/       borrowed C++ battery drivers, Windows only
  hub-openrgb/    borrowed C++ controllers of memory and graphics cards, Windows only
  hub-usb-lights/ borrowed C++ controllers of USB devices, a process of its own, Windows only
  hub-fans/       temperatures and fan control, runs in the helper, Windows only
  hub-agent/      resident process and tray
  hub-ui/         GPUI
  hub-cli/        diagnostics
  hub-helper/     privileged service, optional
  hub-update/     signed updates: search, download and check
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
- Tray: `tray-icon`, in the agent. The panel beside the clock is a second window of `hub-ui`, see [the window process](#the-window-process). History and settings: plain files, see [stored data](#stored-data).
- IPC: named pipe / Unix socket, reachable by the current user only, with no network port.
- UI: `gpui` 0.3 and `gpui-component` 1.1 (both Apache-2.0), with pinned versions. GPUI is still pre-1.0, so `hub-ui` holds no business logic.

**Limit found in `hidapi` (Windows):** it silently omits devices that another program opened with exclusive access. `hub-transport` therefore also asks Windows for the present HID interfaces and reports the locked ones as "in use by another app".

### Battery monitor

One thread in the agent (`monitor.rs`) finds devices, reads them and sleeps in between.

- Windows announces arrivals and removals; a rescan every 5 minutes (30 s on other systems) covers the rest.
- A device with a level is read every 5 minutes, or every minute while charging. After a miss: 3, 5, 10 and 15 s, then every 1 to 10 minutes depending on the state.
- Drivers take exact products, or a protocol that the device announces. Each gets one collection per unit and the list of all others, since some protocols use two.
- A driver can name the unit itself, for example by its HID++ unit id. The cable and the receiver then show up as one device. Razer, SteelSeries and HyperX have no such id, so there the model name joins them.
- A product without a level, a driver that recognizes it or lights is not listed with the devices. It goes to the unknown devices on the settings page, which covers empty receivers and devices held by another program.
- "No reading" appears only after 3 misses. The last level is kept with its time, also across restarts.
- Clients ask for the snapshot after the revision they have, and the agent answers when it changes. Nobody polls.
- The numbers of the page Computer and of the fans are not in the snapshot. The agent reads them when the window asks, and the window asks only while such a page is open. `hub-agent/src/computer_windows.rs` reads them without administrator rights.

### The window process

`hub-ui` draws the window and the tray panel in one process, which ends with the last of them.

- The agent starts it with `--commands` and writes one word per line to its input: `window` or `panel` (`hub-ipc/src/window.rs`). No other program can write there. Without that option it opens the window.
- A click on the tray icon asks for the panel, when that is turned on. A double click always asks for the window. Windows reports the first click of a double click too, so the panel can show for a moment before the window.
- The panel closes when it loses the focus, with Escape, with another click on the icon and when the agent ends. The click that takes the focus away does not open it again.
- The agent installs an update only while neither of them is open.

### Languages

The app speaks English, Brazilian Portuguese, Spanish and German.

- It follows the language of the system until the user chooses one in the settings. Any Portuguese, Spanish or German of a system counts, and every other language means English.
- Each text stands in the code in all four, with `say!` (`hub-core/src/language.rs`). A missing translation or argument does not compile. Files of translations would need a library, and a gap in them would only show while the app runs.
- The window and the agent each read the choice from the settings. The agent needs it for the menu of the tray icon, the notifications and the reasons why something failed.
- The helper and the drivers make up a few names, such as "Processor". They stay English in the messages and are translated where they are shown, by `local_name`.
- The console, `hub-cli` and exact errors for a report stay in English. So do the documentation and the notes of a version.

### Stored data

The agent writes to `%LOCALAPPDATA%\deskhub` (`~/.local/state` on Linux, `Application Support` on macOS), or to `HUB_DATA_DIR` when set. A `batteryhub` folder from before the name changed is moved at the first start.

- `devices.json`: last level, alert rule, chosen lights and what was learned about the battery of each device.
- `settings.json`: which notifications are shown, whether updates are searched and installed, the design, the theme, the background and light or dark of the window, the language if the user chose one, whether a click on the tray icon opens the small panel, and whether the guide of the first start was seen. An empty folder means a new user, and only then the file is written at once. The start with Windows is only in the registry.
- `desk.json`: places of the devices, the effect for all of them and the profiles.
- `fans.json`: the fans that the user controls, with their speed or curve. All others are left to the computer.
- `update.json`: the last version that was announced and the last one that was tried. `update.log` is from the installer, and `updates/` has the download until the next search.
- `history.txt`: one line per sample, `<unix seconds> <device id> <percent> <charging>`. A sample is added when the level or the charging state changes, and at least once an hour. Samples older than 30 days are dropped.

Plain files replace the SQLite of the original plan: a few dozen lines per device and day do not justify a C dependency in the resident process.

Low battery alerts use the tray icon, so they need no registration in the system. By default a device alerts once per discharge, at 20%. Two more can be turned off in the settings: a full battery, and about 2 hours of use left.

## Learned battery life

`hub-agent/src/learn.rs` learns from every device by itself. Nothing leaves the computer.

- **Use:** time counts only between readings at most 10 minutes apart. What is lost while the device sleeps counts as lost in use. The estimate appears after 1 hour of use and 10% of the battery (20% for devices that report in steps of 10%).
- **Charges:** start, end and the levels around them, for the last 20. A device on a cable that hides the level gets its final level from the first wireless reading within 30 minutes.
- **Charging pace:** learned from charges with both levels. One that is found at 100% teaches nothing unless the device said when it got there.
- **Newer data weighs more:** the totals are halved after a full battery of discharge or charge.
- A charge that nobody watched for over an hour, for example with the computer off, is closed where it was last seen.

### Windows installation

- Inno Setup, for the current user only: no administrator, in `%LOCALAPPDATA%\Programs` or a folder that the user chooses. That one must be empty or new, because an update waits until every file in it is free.
- `installer/window.iss` draws the window of the installer and of the uninstaller over the one of Inno Setup. `scripts/installer-art.ps1` makes its pictures while building, from the drawing of the keyboard in the app. An update runs silently and shows none of it.
- The uninstaller asks in that window only with `/ASK=1`, which the entry in the installed apps has. Started without it, or silently, it is the one of Inno Setup.
- The language can change while the window is open, so each text has one name per language. What Inno Setup itself says, for rare errors and in the dialog for the folder, stays in the language of the start.
- The shortcut starts `hub-agent`, which opens the window. With an agent already running, it brings that window to the front.
- Starting with Windows is the user's `Run` registry key, with `--background`. The installer offers it once; later the tray menu changes it, and updates keep that choice.
- An update asks the agent to end through `hub-agent --quit`, which waits until its files are free. A silent update starts it again in the background.
- Uninstalling asks whether to delete the stored data, and keeps it by default.
- The executables carry the C runtime, because Windows does not come with `VCRUNTIME140.dll`.
- The licenses of the libraries are installed as `THIRD-PARTY.txt`.
- The uninstaller also removes the helper, for which Windows asks for an administrator.
- `AppId` in `installer/hub.iss` identifies the app across versions and must never change. A new product name also needs the old `Run` value and data folder to be moved.

### Updates

How releases are made and signed is in [releases.md](releases.md).

- One thread in the agent (`updates.rs`) looks 30 s after the start and then once a day, also after sleep. An error is tried again after an hour, or later if the server asks for it.
- It reads one small file from the latest release on GitHub. This does not count against the limits of GitHub's API. The request says only `DeskHub`: no version, no cookies and no sign-in.
- WinHTTP does the transfer, so the agent carries no TLS library.
- Nothing is installed until the user presses the button, unless they turned that on. Then it happens only while the window is closed, and once per version: one that fails waits for the user.
- The installer replaces the folder that the agent runs from and starts the new one. After the button, the window comes back too. It begins only when every file is free, because it cannot bring back what it replaced. If it does not begin, it starts the old agent again.
- Only installed copies do this. The uninstaller beside the program tells them apart.
- The helper in `Program Files` is not replaced, as that needs an administrator. The window offers "Install again" when its protocol is another one.

### One device, several connections

Devices that identify themselves are joined by that identity. The agent remembers which one was last in each place of a receiver (`places.json`), because a receiver cannot tell while the device is away. `PluggedIn` with a level means a wireless device on its cable: it counts as charging, and the old level is always shown with its time. The agent cannot see whether the cable really charges.

For products that do not identify themselves, the agent learns the pair. If a USB product appears while it runs, and the only wireless device of the same maker and kind, read in the last 15 minutes, falls silent, then the product is its cable. That is remembered in `places.json`, and undone when both are in use at once.

### Devices without a driver of our own

On Windows, `hub-wdbm` runs the C++ drivers of the battery reference for them, unchanged. Our drivers go first: those are tested, know the lights and work on every system. A borrowed driver is replaced by one of ours when it matters. See [wdbm.md](protocols/wdbm.md).

### RGB engine

- Prefer firmware modes: send once and stop. Stream frames only for synchronized effects.
- Effects are pure functions of time and position (`hub-core/src/lighting.rs`). The agent and the preview in the window share them.
- One thread in the agent (`lights.rs`) sends at most 20 frames per second, and only when the frame changes. It sleeps unless an effect is moving.
- Moving effects pause while the screen is locked (Windows only so far).
- A device is left alone until the user chooses an effect for it. "Leave lights alone" goes back to that.
- Devices that remember their lights, such as the ASRock board and the Rongyuan keyboards, run the effect themselves. They are written to only after a choice, once.
- While OpenRGB, SignalRGB or the vendor's program runs, nothing is sent and the window names the program. The background service of SignalRGB alone does not count: we assume that it does not control these devices.

**Desk** (`hub-core/src/desk.rs`):

- The desk has 1000 by 440 units. Devices with lights start where such devices usually are, until the user moves them.
- The effect for all devices covers their own choices without changing them. When it is turned off, each device gets its own lights back.
- A device that lacks the effect gets a similar one: breathing for a moving effect, otherwise one color. The window says so.
- Devices that the agent sends frames to share one clock, and each LED sees the effect at its place on the desk. Devices that run effects themselves only get the effect, its color and its direction if they take one. They do not see their place and do not move in step.
- A profile keeps the effect for all devices and the choice of each one, but not the places. Devices that it does not know keep their lights.

### Lights inside the computer

Memory modules and graphics cards are behind buses that Windows only opens to administrators. The app stays without those rights:

- `hub-helper` is a service that the user turns on in the settings. Windows asks once. It copies itself to `Program Files`, because a service with all rights must not run from a folder that other programs can write to.
- It starts on demand, looks for hardware at the first request and ends after 5 minutes without one, unless it controls a fan. The lights stay as they are.
- It takes four requests (`hub-ipc/src/helper.rs`): list the parts, apply an effect to one of them, read the fans, and set the rules for them. Whoever is signed in at this computer can send them, so they carry no address and no bytes. Nobody can over the network.
- `hub-openrgb` blocks every write to the addresses where memory modules keep their identification, whatever a controller asks for. See [openrgb.md](protocols/openrgb.md).
- The agent talks to it on its own thread (`inside.rs`), so the seconds that a search takes do not stop the other lights.
- Equal modules are one device, "RGB memory". Lights that the hardware forgets without power are sent again at each start and after sleep.
- Nothing is searched for while OpenRGB or SignalRGB runs. The agent looks again every minute.

### Lights with the controllers of OpenRGB

- The agent has only the list of what they know, without any of their code. It offers them on the page of a device that has no driver of ours.
- `borrowed.rs` starts `hub-usb-lights` for the devices that the user turned on, and talks to it through its input and output. It starts again when one of them is connected again. It ends with the agent.
- What it finds is a `Part`, as inside the computer. One that `streams` gets the frames of the engine, on a third thread.
- See [openrgb-usb.md](protocols/openrgb-usb.md) for the devices and the precautions.

### Fans

See [fans.md](protocols/fans.md) for the hardware and what happens when something fails.

- The helper follows the temperatures and sets the speeds. The agent only keeps the choices of the user and repeats all of them every 10 seconds. That is also the sign of life without which the helper gives the fans back.
- Without a choice the agent sends nothing and the helper is not started.
- Speeds and temperatures are read only while the fans page is open, every 2 seconds, or every 10 when another window is in front. The tray panel reads them every 2 seconds too, as it closes when it is not in front. They are not part of the snapshot, so other clients do not wake up for them.
- When two users are signed in and both chose speeds, the last one to repeat them wins. Meant for one user at a time.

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
2. Local controllers: DualShock 4, ASRock Polychrome USB, and the Attack Shark K86.
3. Families: Razer, Logitech, Corsair, SteelSeries, HyperX and QMK.
4. Optional bridge as an OpenRGB SDK client, for devices not ported yet.
5. Per-user Windows installer and optional autostart.

### Phase 3: v0.2, fans and internal components
`hub-helper` with PawnIO; sensors and fan curves; RAM (ENE) and GPU RGB. Fans are written, see [Fans](#fans); one motherboard is released for control. Read-only first: identify this motherboard's Super I/O and validate the sensors before allowing writes.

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
