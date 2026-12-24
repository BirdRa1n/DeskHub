# Lights inside the computer

`crates/hub-openrgb/vendor` has the controllers of OpenRGB for memory modules and graphics cards, as they are, compiled as C++. They run only in `hub-helper`, on Windows.

- **Origin:** `Controllers` with an I2C, SMBus or graphics driver interface, and what they need, at the commit in [README.md](README.md). GPL-2.0-or-later.
- `shim` stands in for the parts of OpenRGB that they expect: settings, log, detection and the base class of a controller. `shim/bridge.cpp` detects, describes and applies.
- **Memory:** ENE (used by many brands), Corsair, Crucial, Gigabyte, HyperX, Kingston Fury, Patriot and T-Force. Through [PawnIO](https://pawnio.eu), which the user installs, and its signed modules.
- **Motherboards:** older boards with their lights on that same bus, from ASRock, ASUS, Gigabyte and MSI. They need PawnIO too.
- **Graphics cards:** 936 models, known by the exact maker and model numbers, plus the lighting interface of the NVIDIA driver. Through the driver of the card, without PawnIO.
- **Left out here:** USB devices, which are in [openrgb-usb.md](openrgb-usb.md), and lights on the network or a serial port.

## Safety

Memory modules keep their identification on the same bus as their lights. Damaging it can stop a computer from starting.

- `shim/guard.h` checks every transfer before PawnIO sees it. It refuses writes to `0x30`-`0x37` and `0x50`-`0x57`, except those that select a page to read. The tests cover it.
- A graphics card that is not in the list is not touched.
- Nothing is saved to the memory of a device, unless its only way to set an effect does that itself. Those are only written to after a choice.
- Only modes that the device runs by itself are used. No frames are sent.

## Effects

Each device has its own names for its modes. `src/modes.rs` maps them to our effects, and an effect without a mode is not offered. A device with one color per light gets the same color on all of them.

To update: copy the files again from a newer commit, and change the commit here and in `NOTICE`. Do not edit the files in `vendor`.

**Tested on hardware:** four ENE memory modules (DDR4) on an ASRock B550M were found, and all four showed the chosen color. The other effects were not tried. A search takes a few seconds with `timeBeginPeriod(1)`, and about a minute without it. Graphics cards: not tested.

On an ASUS PRIME X470-PRO with four Asgard DDR4 modules (two `VMA45UG-MEC1U2AV5`, two `VAM4UX32C188G-DVALWN`), all four modules and the board were found, and its owner saw the lights of both change from the app. Which effects were tried was not noted. ASUS Armoury Crate was removed first.

## Seen, but without lights here

- **Gigabyte GeForce RTX 4060 AERO OC, `10DE:2882 1458:410A`:** not in the list. A file in the [forum of SignalRGB](https://forum.signalrgb.com/t/gigabyte-nvidia-geforce-rtx-4060-gaming-oc/2113) names `0x55`, as for the Gaming OC. On one card the check of `GigabyteRGBFusionGPUController` failed there. The lights of that card are dark and the program of Gigabyte does not reach their chip either (`GetFWVersion probe fail`), so the card may be faulty and the address stays unconfirmed.
