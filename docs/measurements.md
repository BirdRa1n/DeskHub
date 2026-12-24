# Measurements

Reproduce with `scripts/measure.ps1` after `cargo build --release`. Results depend on the machine.

## Updates, 2026-12-23

Same machine. Release build, one reading each, with the server on this computer and without TLS.

| Scenario | Private working set | Private commit |
|---|---|---|
| Agent before any search | 2.0 MB | 2.8 MB |
| Agent after 4 searches | 3.0 MB | 4.2 MB |
| Agent after 2 downloads of 7 MB | 2.8 MB | 3.9 MB |

- An update takes 2 to 9 s from the button to the new version. Most of it is the window ending.

## Lighting, 2026-12-23

Same machine and method, with no lights controlled.

| Scenario | Private working set | Private commit | CPU (of one core) | RAM target |
|---|---|---|---|---|
| Agent idle | 1.4 MB | 2.0 MB | 0% | 15 MB |
| Agent after serving the window | 1.5 MB | 2.1 MB | 0% | 15 MB |
| Dashboard open, idle | 16.2 MB | 85.5 MB | 1.1% | 150 MB |

- An agent with a moving effect is not measured yet: it needs the controller turned on.

## Battery monitoring, 2026-12-23

Same machine and method. The agent now watches and reads the devices of this PC.

| Scenario | Private working set | Private commit | CPU (of one core) | RAM target |
|---|---|---|---|---|
| Agent idle | 1.3 MB | 1.8 MB | 0% | 15 MB |
| Agent after serving the window | 1.3 MB | 1.8 MB | 0% | 15 MB |
| Dashboard open, idle | 16.1 MB | 85.4 MB | 0.8% | 150 MB |

- 15 s can miss a routine read, which happens every 1 to 5 minutes.
- The idle CPU of the window comes with GPUI: on Windows it keeps a thread that wakes at every screen refresh.
- There is still no long leak test.

## Phase 0B, 2026-12-23

Windows 11, Ryzen 5 5600X, RTX 5070. Release build, 15 s per scenario, one run.

| Scenario | Private working set | Private commit | CPU (of one core) | RAM target |
|---|---|---|---|---|
| Agent idle | 1.1 MB | 1.6 MB | 0% | 15 MB |
| Agent after serving the window | 1.2 MB | 1.7 MB | 0% | 15 MB |
| GPUI window open, idle | 14.5 MB | 70.3 MB | 0.9% | 150 MB |

- The agent does not poll batteries or send RGB yet. Usage will grow in phases 1 and 2.
- The window is minimal. Images, charts and animations will add to it. GPU memory is not included.
- The idle window still uses a little CPU. Investigate in phase 1.
- There is no long leak test yet.
