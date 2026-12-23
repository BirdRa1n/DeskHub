# SteelSeries

- **Origin:** `src/drivers/steelseries.cpp` in Wireless-Device-Battery-Monitor. Headsets follow [HeadsetControl](https://github.com/Sapd/HeadsetControl), mice follow [rivalcfg](https://github.com/flozz/rivalcfg).
- **Read only.**

| Products (`1038`) | Request | Level |
|---|---|---|
| Arctis 1, 7X: `12B3` `12B6` `12D7` | `06 12` | percentage |
| Arctis 7, Pro: `1252` `1260` `12AD` | `06 18` | percentage |
| Arctis 9: `12C2` | `00 20` | raw, `64` to `9A` |
| Arctis Pro Wireless: `1290` | `00 40 AA` | 0 to 4 |
| Arctis Nova Pro Wireless: `12E0` `12E5` `225D` | `06 B0` | 0 to 8 |
| Arctis 7+, Nova 3P, 5 and 7, GameBuds | `00 B0` | 0 to 4 or percentage |
| Aerox and Prime Wireless | `D2`, or `92` on the cable | steps of 5%, percentage on Gen 2 |
| Rival 3 Wireless, 650: `1830` `1872` `1726` `172B` | `AA 01` | percentage |
| Rival Pro: `1880` | `92` | percentage |

- SteelSeries GG talks on the same interface, so the mouse request is repeated every 100 ms for up to a second.
- **Differs from the reference:** levels out of range are unknown instead of clamped.
- **Not ported:** the headsets in `steelseries_elite.cpp`.
- **Tested on hardware:** no.
