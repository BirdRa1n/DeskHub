# Protocols

One file per family. Every port records its origin, commit and what was tested on hardware.

| Reference | License | Pinned commit |
|---|---|---|
| [Wireless-Device-Battery-Monitor](https://github.com/krisgfx9/Wireless-Device-Battery-Monitor) | GPL-3.0 | `c745b8f81357fd368a506d3080117f50b14d82f7` |
| [OpenRGB](https://github.com/CalcProgrammer1/OpenRGB) | GPL-2.0-or-later | `a4d6ce27d8c031390cefa133e18d0257e3b898f2` |
| [sharkfin](https://github.com/dniminenn/sharkfin) | GPL-3.0 | `5402ec28bce88e0654df9b8ce8e58d5f98764149` |
| [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor) | MPL-2.0 | `7da52322f125211eb1a0f2a57b09dcb73333a1b1` |
| [PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) | LGPL-2.1 | `b232c3aa73273dd5c5674a31719f309569a6ff15` |

| Family | Devices | Tested on hardware |
|---|---|---|
| [Xenta](xenta.md) | Attack Shark X6 / R1 mouse | yes |
| [Rongyuan](rongyuan.md) | 81 receivers for keyboards and mice of many brands | yes, with the Attack Shark K86 |
| [PlayStation](playstation.md) | DualShock 4, DualSense, DualSense Edge | no |
| [Logitech](logitech.md) | HID++ mice, keyboards and headsets | no |
| [Razer](razer.md) | mice and keyboards | no |
| [SteelSeries](steelseries.md) | Arctis headsets, Aerox, Prime and Rival mice | no |
| [Corsair](corsair.md) | Void, Virtuoso and HS headsets, Slipstream and Sabre devices | no |
| [HyperX](hyperx.md) | Cloud headsets, Pulsefire mice | no |
| [DAREU](dareu.md) | EM901X mouse | yes |
| [Xbox](xbox.md) | Xbox One and Series controllers, on Windows | no |

| [Everything else](wdbm.md) | 148 drivers of the reference, on Windows | no |

Lights, ported from OpenRGB (Rongyuan also from sharkfin, VIA written from its protocol, DAREU from the official program):

| Family | Devices | Tested on hardware |
|---|---|---|
| [ASRock Polychrome USB](asrock.md) | motherboard lighting | yes, on one board |
| [Rongyuan](rongyuan.md#lights) | 1249 keyboards of many brands, on their cable and through their receiver | yes, with the Attack Shark K86 |
| [VIA](via.md) | QMK keyboards on their cable: one color and off | no |
| [DAREU](dareu.md#lights) | EM901X mouse, on its cable and through its receiver | yes |
| [Other USB lights](openrgb-usb.md) | 1084 products, only after the user turns them on, on Windows | only the way to them, with an ASRock board |
| [Inside the computer](openrgb.md) | memory modules and 936 graphics cards, on Windows | memory: yes, with ENE modules on two computers; motherboards: yes, on one ASUS board; graphics cards: no |
| [PlayStation](playstation.md#light-bar) | light bar of the DualShock 4 | no |

Fans and temperatures, on Windows: see [fans.md](fans.md).

Families that were not tested on hardware are **experimental**. They pass tests with frames built from the reference's documentation and tests, which does not prove that a real device behaves the same.

Two identical units are read separately with Logitech, Xenta, Rongyuan and PlayStation. In the other HID families only the first of them is read. Razer, SteelSeries mice, Corsair Bragi and Compx devices, and most of HyperX also need report sizes, which we only read on Windows so far.

We found no declared license in SignalRGB's public plugin repository. Do not copy code from it.
