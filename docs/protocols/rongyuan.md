# Rongyuan (keyboards and 2.4 GHz receivers)

- **Origin:** `src/drivers/rongyuan.cpp` in Wireless-Device-Battery-Monitor.
- **Enabled IDs:** the 81 receivers of the reference, interface 2, usage `FFFF:0002`.
- **Query:** feature report `[00][F7][00...]`, 65 bytes. It changes no setting.
- **Reply:** `[00][ok][keyboard %][mouse %][keyboard offline][mouse offline][ready]`.
- The protocol does not report charging. "Offline" can mean switched off, asleep or on the cable.
- **Tested on hardware:** the receiver answers and reports the keyboard offline (it was on the cable). On 2.4 GHz it reported 100%, then 96% and 94% within the hour after leaving the cable.

### Messages to the keyboard

- **Origin:** `docs/PROTOCOL.md` in sharkfin.

The receiver passes on what it does not know itself:

1. Ask `F7` until the byte *ready* is 1.
2. `F6 0A` selects the keyboard.
3. Send the command of the keyboard, with its checksum.
4. For an answer: ask `F7` until the byte *ok* is 1, send `FC` and read.

The receiver holds one answer at a time, so battery and lights take turns.

### Model number

Some brands share one USB id for more than a hundred keyboards: `3151:4015` is the Attack Shark K86, the Akko 5075B Plus and others. So a keyboard is only recognized by the number that it answers to `8F`, on its cable and through its receiver, once per connection. The K86 answers 1168. For the mouse, `F6 05` goes before it, only on `3151` receivers and only while they have no keyboard.

`crates/hub-drivers/data/rongyuan-boards.tsv` has 1529 models, 1249 of them with lights. `scripts/rongyuan-boards.py` builds it from the data of sharkfin at the pinned commit. Columns:

1. Model number.
2. USB ids of the cable.
3. Lights, or `-` when the reference does not know their commands for sure. Four characters: family (`y` for yc500, `g` for gen2), color option for all colors (`7` or `8`; the other one is a single color), directions of the wave (`4`, `2` for only down and up, `0`), brightness steps.
4. Name. Where the reference only has the name of a driver as the brand, the brand is left out.

- The cable uses usage `FFFF:0002`, or `FFFF:0001` with a feature report of 65 bytes. The K86 has a `FFFF:0001` without one, which takes no commands.
- Three ids are a receiver of one brand and a cable of another. They count as receivers.
- The Akko 3098B and 5108B Plus take commands on their keyboard collection instead. Windows does not let us use it, so they are not recognized.

### One keyboard, two connections

The model number joins the cable and the receiver of a keyboard. It cannot tell two of the same model apart. The agent remembers in `places.json` which one was last in each receiver, for when it is off or on its cable. An empty receiver counts as the one of the keyboard on the cable, until something else connects to it.

On the cable a keyboard shows its last level with the time, because there is no query for the level over the cable: sharkfin found none on the collection of the keyboard.

**Tested on hardware**, with the K86 only: it tells its model on the cable and through the receiver, and it is one device on both.

## Lights

- **Origin:** `Controllers/RoyuanKeyboardController` in OpenRGB, profile `EpomakerLegacy`. Speed, receiver and differences between models from sharkfin.
- Before every change the agent asks for the model number again. It stops if the lights of that model are not in the table. Through the receiver it then reads the lights back, because the receiver accepts a change even if the keyboard never gets it.
- **The keyboard is treated as keeping every change**, as OpenRGB marks it. So it only gets whole effects, after a choice of the user, never frames.

Feature reports have 65 bytes, with report id `00` first:

| Report | Meaning |
|---|---|
| `00 07 mode speed brightness option R G B checksum` | Sets the lights |
| `00 87 00 00 00 00 00 00 78` | Asks for them. The answer has the same layout as `07` |

- Speed is a time between steps: from 5, the slowest, to 1 on yc500, and from 4 to 0 on gen2. Brightness goes from 0 to 4 on most models. Option `07` is one color and `08` is all colors, or the other way around on some models. Drift adds its direction to it: `00` right, `10` left, `20` down, `30` up.
- Checksum: `FF` minus the low byte of the sum of the 8 bytes before it. For the K86 OpenRGB uses the next power of two minus the sum minus 1, which differs for sums up to 128. The keyboard silently drops those reports, so "off" and very dark colors failed until we changed it.
- Modes used: `00` off, `01` static, `02` breathing, `04` drift (wave, and rainbow with option `08`), `06` twinkling stars (sparkle).
- White is sent as `FAFAFA`, as the programs of the makers do.
- The protocol takes one color for the whole keyboard, so there are no gradient and battery effects.

**Tested on hardware**, with the K86 only: 2026-12-23. After static, a very dark static, breathing, wave, rainbow, sparkle and off were applied, the keyboard answered `87` with the mode, speed, brightness, option and color that were sent. Its original setting was then restored. The user watched and confirmed that every effect looked right. The keyboard also stored the left direction for the wave, and the user confirmed the result. Not confirmed yet: the up and down directions, and what survives a power cycle.
