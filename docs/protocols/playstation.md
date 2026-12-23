# PlayStation controllers

- **Origin:** `src/drivers/playstation.cpp` in Wireless-Device-Battery-Monitor.
- **Enabled IDs:** `054C:05C4`, `09CC` (DualShock 4), `0BA0` (its wireless adapter), `0CE6` (DualSense), `0DF2` (DualSense Edge).
- **The battery is read only.** The level is part of the input report, in steps of 10%:

| Controller | USB | Bluetooth |
|---|---|---|
| DualShock 4 | report `01`, byte 30 | report `11`, byte 32 |
| DualSense | report `01`, byte 53 | report `31`, byte 54 |

- Over Bluetooth the controller sends short reports without a level until some program reads feature report `05`. That switches it for every program and breaks input in older games, so we do not do it. The level shows up once Steam or a game has switched it.
- **Tested on hardware:** not yet.

## Light bar

- **Origin:** `Controllers/SonyGamepadController/SonyDS4Controller` in OpenRGB.
- **Models:** DualShock 4 and its wireless adapter. The DualSense is not ported yet.

| Link | Report |
|---|---|
| USB | `05 flags 00 00 weak strong R G B on off` |
| Bluetooth | `11 C0 00 flags 00 00 weak strong R G B on off`, 78 bytes. The last 4 are the CRC-32 of `A2` and the first 74 |

- OpenRGB sends the flags `07`: rumble, color and blinking. We send `02`, only the color, so that a rumble started by a game goes on.
- Nothing is sent until the user chooses an effect. Over Bluetooth this report may switch the controller to full input reports, with the side effect described above. To be checked on hardware.
- **Tested on hardware:** not yet.
