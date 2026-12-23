# Corsair

- **Origin:** `src/drivers/corsair.cpp` in Wireless-Device-Battery-Monitor. Void follows [HeadsetControl](https://github.com/Sapd/HeadsetControl), Bragi follows [ckb-next](https://github.com/ckb-next/ckb-next).
- **Read only.** Devices are never switched to software control.

| Protocol | Products | Request |
|---|---|---|
| Void | Void, HS70 and similar headsets | `C9 64` |
| Bragi | Virtuoso, HS80, Slipstream receivers | GET of property `0F` (level), `10` (charging), `12` (product id), `36` (connected children) |
| Compx | Sabre V2 Pro: `2B28` `2B2A` `2B34` `2B35` | report `08`, commands `03` and `04`, with a checksum |

- A receiver holds up to seven devices, and each is listed on its own.
- **Differs from the reference:** it sends Bragi requests to every Corsair product with the `FF42` collection. Hubs and coolers have that collection too, so we only ask the 13 products that it names.
- **Tested on hardware:** no.
