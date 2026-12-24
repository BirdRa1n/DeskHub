# USB devices with the controllers of OpenRGB

`crates/hub-usb-lights/vendor` has the USB controllers of OpenRGB, as they are, compiled as C++. They run in a process of their own, `hub-usb-lights`, on Windows. They light devices that no driver in `hub-drivers` knows.

- **Origin:** `Controllers` with a HID interface, and what they need, at the commit in [README.md](README.md). GPL-2.0-or-later.
- **Devices:** 1102 entries for 1084 vendor and product numbers, in `crates/hub-agent/data/openrgb-usb.tsv`. Razer, Corsair, ASUS, SteelSeries, Thermaltake, Cooler Master, Logitech, HyperX, Wooting, Roccat, NZXT, Lenovo, Cherry and others.
- `shim` stands in for the parts of OpenRGB that they expect. It shares `shim/base` with `hub-openrgb`.

## Safety

Opening a device already sends commands to it, and almost none of these controllers were tested with this program.

- Nothing is opened until the user turns the device on, on its page. The process does not even run before that.
- `shim/gate.h` replaces the functions that list and open HID devices. The controllers only see the products that the user turned on, whatever they look for.
- Products with a driver of ours are not offered.
- Nothing starts while OpenRGB or SignalRGB runs.
- Nothing is saved to the memory of a device, unless its only way to set an effect does that itself. Those get no frames, only one command after each choice.
- After a crash it stays off until the user tries again or connects the device again.

## Left out

| What | Why |
|---|---|
| MSI Mystic Light motherboards | OpenRGB notes that this once could break boards for good. It calls that fixed, but nobody tried it here |
| Sinowealth keyboards | Disabled in OpenRGB, because it broke some |
| Detectors without a product number | They would try unknown devices |
| Serial ports, libusb, network, Windows Dynamic Lighting | Other ways to connect |
| QMK with the OpenRGB protocol | Needs settings by hand. See [via.md](via.md) |

## Effects

A device with a "Direct" mode gets frames, so it follows the desk like our own drivers. Others get their own modes through `hub-openrgb/src/modes.rs`. All controllers of one product, and equal devices, are lit together.

LED strips do not say how long they are. A header counts as 60 LEDs, or as many as it can have.

## To update

Copy the files again from a newer commit, and change the commit here and in `NOTICE`. Do not edit the files in `vendor`. Then write the list again:

```
HUB_UPDATE=1 cargo test -p hub-usb-lights
```

**Tested on hardware:** one device, the ASRock B550M Legendary board (`26CE:01A2`), which the app itself lights with its own driver. The process found its five zones in 0.3 s and set a static blue, and the board reported that color in all five. The user saw it on the lights. The LED counts and the color order stayed as they were. No device was tested with frames, and none that is offered in the app.
