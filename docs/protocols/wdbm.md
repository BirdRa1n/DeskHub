# Drivers of Wireless-Device-Battery-Monitor

`crates/hub-wdbm/vendor` has 148 battery drivers of the reference, as they are, compiled as C++. They read the devices that our own drivers do not know, on Windows. See its README for the list of devices.

- **Origin:** `src/drivers` and the headers that it needs, at the commit in [README.md](README.md). GPL-3.0.
- `src/bridge.cpp` runs them in the order of `PollDevicesSnapshot`. The agent calls it from one thread, at most as often as its own drivers.
- **Left out:** HeadsetControl (starts another program), Phone Link (reads the files of another program), the auto-detection (asks devices that nobody knows), the XInput fallback and the list of unsupported devices.
- **Never touched by them:** products that one of our drivers reads, bootloaders, and the HyperX Cloud Stinger 2 Wireless `03F0:0D93`.
- Some of them listen to Bluetooth broadcasts, but only once a headset or controller that needs it is connected. The one for the Logitech G435 keeps data in the registry, under `Software\WirelessBattery\G435`.
- They only read. A few queries can wake a sleeping device, as in the reference.

To update: copy the files again from a newer commit, compare the list in `bridge.cpp` with `PollDevicesSnapshot`, and change the commit here and in `NOTICE`. Do not edit the files in `vendor`.

**Tested on hardware:** the drivers for the Attack Shark X6 / R1 and K86 read the same levels as ours. The others: only that they compile and find nothing on a computer without their devices.

## Headsets with the receiver `040B:0897`

The Havit Fuxi-H3 and H7, Redragon H510-PRO, H848 and H878 and others use it. We found no way to read their battery:

- The receiver has media keys and a vendor collection `F100:0000`, with input reports of 12 bytes and output reports of 64.
- We listened to both with a Fuxi-H7 on 2026-12-23, first for 45 seconds without touching it, then for 75 seconds while its owner was asked to use the keys, turn it off and on, and charge it. Only the key presses came, as report `02` with a bit per key: volume, play, tracks and mute. The vendor collection sent nothing. We sent nothing.
- According to the reference, HAVIT says that the receiver does not pass the level on, and the only commands on that collection are the firmware update and a check of the receiver ([issue 1056](https://github.com/krisgfx9/Wireless-Device-Battery-Monitor/issues/1056)). So we do not send guesses to it.
- Over Bluetooth, Windows may report the level, and then the agent shows it.
