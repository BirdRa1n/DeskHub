# Logitech HID++

- **Origin:** `src/drivers/logitech.cpp` in Wireless-Device-Battery-Monitor. Its references: Logitech's HID++ 2.0 drafts, [Solaar](https://github.com/pwr-Solaar/Solaar), [HeadsetControl](https://github.com/Sapd/HeadsetControl).
- **Enabled IDs:** every `046D` product with a HID++ collection: `FF00:0001` (7-byte messages), `FF00:0002` or `FF43:0202` (20 bytes), and `FF43:0301`/`0302` on `C0A4`, `C0A9`, `C36D` and `C54F`. Devices list their own features, so there is no table of models.
- **Never asked:** receivers in update mode (`AAxx`, `ABxx`, or a product name that says so).
- **Read only.** A ping, then the features below. Register reads for HID++ 1.0 devices.

| Feature | Content |
|---|---|
| `1004` | percentage, or four steps on devices that do not measure |
| `1000` | percentage |
| `1001` | voltage of mice and keyboards |
| `1F20` | voltage of headsets |
| `0005`, `0003` | name and type, unit id |

- The unit id is the same through the receiver, the cable and Bluetooth, so the device is listed once.
- **Differs from the reference:** a level of 0 is unknown, since a device that answers is not empty; "fully charged" is not shown as charging; no special rule for the MX Master 4.
- **Not ported:** G435, G735, G PRO X 2, G522, G325, G321 and ASTRO A20 X. They speak other protocols and are listed without a level.
- **Tested on hardware:** no.
