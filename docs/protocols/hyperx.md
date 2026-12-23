# HyperX

- **Origin:** `src/drivers/hyperx.cpp` in Wireless-Device-Battery-Monitor, which credits several projects at the top of the file.
- **Enabled IDs:** HP `03F0` and Kingston `0951`, see `MODELS` in `crates/hub-drivers/src/hyperx.rs`.
- **Read only.**

| Products | Request |
|---|---|
| Cloud III, Cloud II Core, Cloud Flight 2 | `66 <command>` |
| Cloud III S, Cloud Stinger 3 | `0C 02 03 01 00 <command>` |
| Cloud II (HP) | `06 FF BB <command>` |
| Cloud II (Kingston), Cloud Flight S | `06 00 02 00 9A 00 00 68 4A 8E 0A 00 00 00 BB <command>` |
| Cloud Alpha | `21 BB <command>` |
| Cloud Alpha 2, Pulsefire Haste 2, Saga Pro | `52 01` (link), `50 02` (level) |
| Cloud Flight | `21 FF 05`, a voltage |
| Cloud Stinger Core, Cloud Core | feature report `FF`, a voltage |
| Pulsefire Haste, Dart | `51` |

- The Haste 2 reports 40% for about 5 s after it powers on. Levels in the first 6 s after its link comes up are ignored.
- **Left out on purpose:** the Cloud Stinger 2 Wireless (`03F0:0D93`). The reference reports that queries made its receiver drop the headset. It is listed without a level.
- **Tested on hardware:** no.
