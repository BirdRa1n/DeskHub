# DAREU EM901X

One mouse with two ids: `260D:1090` on its cable and `260D:1074` through its receiver. Only these are used.

- **Origin of the battery:** `src/drivers/dareu.cpp` in Wireless-Device-Battery-Monitor.
- **Origin of the lights:** the official program "EM901X AIM-WL" from `dareu.com/drivers`, `OemDrv.exe` 1.0. We read how it builds its commands and copied no code.

Commands are feature reports of 17 bytes on usage `FF02:0002`, interface 1. Answers are input reports of 17 bytes on usage `FF01:0000` of the same interface:

| Report | Meaning |
|---|---|
| `08 04 00 ... checksum` | Asks for the battery. Byte 6 of the answer is the level, byte 7 is 1 while it charges |
| `08 08 00 00 A0 07 00 ... checksum` | Reads the 7 bytes of the lights |
| `08 07 00 00 A0 07 data checksum` | Writes them |

- The checksum is `55` minus the sum of the 16 bytes before it. An answer starts with `09` and the command. Byte 2 is 0 when it worked, and the data starts at byte 6. We do not check the checksum of an answer, because it follows another rule.
- `07` and `08` reach other settings of the mouse too, at other addresses. The driver only ever uses `A0` with 7 bytes.

## Lights

The 7 bytes are `mode R G B speed brightness checksum`. All of them add up to `55`.

| Mode | Name in the official program | Here |
|---|---|---|
| `00` | Streaming | rainbow |
| `01` | Breathing | breathing |
| `02` | Steady | static |
| `03` | Neon | not used |
| `04` | OFF | off |
| `05` | Scrolling | wave |
| `07` | Colorful breathing | not used |

- Speed has ten steps: from `FF` to `28`, and from `0A` to `01` in mode `00`. The smallest is the fastest.
- Mode `00` shows all colors, but the mouse also keeps a color with it. When that was pure green, the owner only saw green. So we always send `11 00 FF`, which worked.
- Brightness has ten steps: from `2D` to `FF`, and from `48` to `FC` in mode `00`. 0% turns the lights off.
- **The mouse keeps every change**, also without its cable. So it only gets whole effects after a choice of the user. The driver first reads the lights, writes nothing if they are already right, and reads them back once. If the 7 bytes have a wrong checksum, it writes nothing.

## One mouse, two connections

While the mouse is on its cable, its receiver still answers with an old level, and does not answer about the lights. So the receiver counts as empty while the cable is there. Two EM901X on one computer are not told apart.

Two more answers are not used, seen on hardware on 2026-12-24:

- Just connected to its cable, the mouse says 100% and not charging, with a real level of 75% to 80%. The next answer, minutes later, was right. So 100% on the cable only counts after the mouse said that it charges.
- Without its cable again, the receiver still says that the mouse charges. So "charges" only counts on the cable. A mouse on a charger that is not this computer is not shown as charging.

**Tested on hardware:** 2026-12-24, with one EM901X.

- On its cable: the battery and the lights were read, and one static color was written and read back.
- Through the receiver, without the cable: the agent wrote every effect of the table and read it back. The owner watched static, breathing, wave and rainbow and confirmed them, and saw that the rainbow is faster at a higher speed.
- Once the owner saw the lights go dark for a moment between two effects. We do not know why.
- Not tried: effects through the agent on the cable, a sleeping mouse, and how "off" looks.
