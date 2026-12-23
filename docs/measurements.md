# Measurements

Reproduce with `scripts/measure.ps1` after `cargo build --release`. Results depend on the machine.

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
