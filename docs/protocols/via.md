# VIA (QMK keyboards)

- **Origin:** `quantum/via.h` and `quantum/via.c` in [QMK](https://github.com/qmk/qmk_firmware) (GPL-2.0-or-later) at `8994cbebf5784968a835ca128e154bf2ea82a5c5`. We read them for the protocol and copied no code.
- **Devices:** any keyboard on its cable with usage `FF60:0061` and reports of 32 bytes, from version 12 of the protocol on. The web configurators VIA and Vial use the same.
- **Left alone:** receivers, products without a name, bootloaders, and the vendors `0C45`, `106C`, `342D` and `391D`, which use the same collection for other protocols.

| Command | Meaning |
|---|---|
| `01` | Version of the protocol |
| `08 channel value` | Reads a value. An answer that starts with `FF` means that it does not exist |
| `07 channel value data` | Changes a value |
| `09 channel` | Saves the channel |

- Channel 3 is the lights under each key and 2 those around the case. The first one that answers is used.
- Values: 1 brightness, 2 effect, 4 hue and saturation.
- Effect 0 is off and 1 is one color. Each keyboard numbers the other effects in its own way, so we only offer these two.
- The change is read back before it is saved, once per choice of the user.

**Tested on hardware:** no.
