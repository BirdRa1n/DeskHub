# ASRock Polychrome USB

- **Origin:** `Controllers/ASRockPolychromeUSBController` in OpenRGB.
- **Enabled IDs:** `26CE:01A2` (motherboards), `26CE:01A6` (DeskMini LED strip).
- **Every change is kept by the controller**, according to OpenRGB. So the driver only sends whole effects, after a choice of the user and 600 ms without another one. It never streams frames, never writes at startup and never retries by itself.

Requests and answers have 64 bytes, without a report id. In an answer, byte 3 repeats the third byte of the request and values start at byte 4.

| Request | Meaning |
|---|---|
| `14 00 01` | Zones that the board has, one bit each |
| `14 00 02` | LEDs of each of the 8 zones; `1E` means absent |
| `14 00 03` | Zones that take red before green, one bit each |
| `11 00 zone` | Reads one zone, with the same layout as `10`. Used only by hand, to check the result |
| `10 00 zone mode c1 c2 blue speed FF` | Sets one zone. `c1 c2` is green, red, or the opposite when the bit above is set. Speed `00` is the fastest |

Modes used: `00` off, `01` static, `02` breathing, `07` wave, `0E` rainbow. There is no brightness, so it is applied to the color.

**Not ported:** writing the color order and the LED counts (`15`), which changes the configuration of the board, and the per-LED mode (`E3`), whose effect on the memory of the controller is unknown.

**Tested on hardware:** B550M Legendary, 2026-12-23. It has zones 0, 1, 2, 3 and 6, with 1, 1, 80, 79 and 8 LEDs. After a static color was applied, all five answered `11` with that mode and color. The agent also stayed away while OpenRGB was running. The user saw blue on every connected light, so the color order is right. The board also reported breathing, wave and rainbow in all five zones after each was applied, and the user saw all three move. One effect for the board and the Attack Shark K86 together was also confirmed by the user. Not confirmed yet: whether the wave shows the chosen color, which the board stores with it, and what survives a power cycle.
