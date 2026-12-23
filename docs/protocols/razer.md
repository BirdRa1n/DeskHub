# Razer

- **Origin:** `src/drivers/razer.cpp` in Wireless-Device-Battery-Monitor, which follows [OpenRazer](https://github.com/openrazer/openrazer). The product tables come from OpenRazer at `cd5c4243bfafb08df7e2d2963367c3c150626eac`.
- **Enabled IDs:** the 121 mice and 126 keyboards of those tables, on collections with a 91-byte feature report.
- **Read only.** Class `07`, command `80` (level, 0 to 255) and `84` (charging). Class `00`, command `BF` lists the two devices of a HyperSpeed Multi-Device receiver.
- Synapse uses the same report. A reply must match the request and its checksum, or we ask again.
- The receiver answers "timeout" for a device that sleeps and for one that is off. We call both asleep.
- The cable and the receiver have different ids. They are joined by product name.
- **Differs from the reference:** products outside the tables are not asked; a level of 0 without charging is unknown.
- **Not ported:** headsets (Barracuda, BlackShark, Kraken, Nari).
- **Tested on hardware:** no.
