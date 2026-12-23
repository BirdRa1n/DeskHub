# Xbox controllers

- **Origin:** `src/drivers/xinput.cpp` and `src/coarse_level.h` in Wireless-Device-Battery-Monitor.
- **Windows only.** Asks `Windows.Gaming.Input` for the battery report of each controller. Nothing is sent to the device by us.
- **Enabled:** Microsoft controllers, GameSir (`3537`) and the 8BitDo Ultimate 3 for Xbox (`2DC8:2072`). We ask only while Windows lists an Xbox controller among the HID devices.
- **Not supported:** Xbox 360 controllers and those that imitate one (`045E:028E`, `0719`, `02A1`). They only know four levels, and Windows reports a constant 100% for them. Headsets plugged into a controller are not listed either.
- Windows does not say which HID device a controller is, so the link shows as receiver even over Bluetooth.
- **Tested on hardware:** no. The Windows call was tested without a controller.
