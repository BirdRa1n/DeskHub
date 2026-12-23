# Rongyuan (2.4 GHz receivers)

- **Origin:** `src/drivers/rongyuan.cpp` in Wireless-Device-Battery-Monitor.
- **Enabled IDs:** `3151:4011`, interface 2, usage `FFFF:0002`.
- **Query:** feature report `[00][F7][00...]`, 65 bytes. It changes no setting.
- **Reply:** `[00][ok][keyboard %][mouse %][keyboard offline][mouse offline][ready]`.
- The protocol does not report charging. "Offline" can mean switched off, asleep or on the cable.
- **Tested on hardware:** the receiver answers and reports the keyboard offline (it was on the cable). The level still has to be read with the keyboard on 2.4 GHz.
