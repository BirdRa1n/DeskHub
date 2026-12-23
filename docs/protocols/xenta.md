# Xenta (2.4 GHz receivers)

- **Origin:** `src/drivers/misc_mice.cpp` and `xenta_protocol.cpp` in Wireless-Device-Battery-Monitor.
- **Enabled IDs:** `1D57:FA60`, usage page `000A`.
- **Listen only.** The receiver broadcasts `[03][model][40 or 41][state][level]` about every 2 s.
- State `2` = full on external power, `3` = charging.
- Models `10` and `B3` report tens (0 to 10). Model `00` uses tiers and is not ported yet: its level shows as unknown.
- Every link-up starts with a false 100%, so a reading needs two equal frames in a row.
- **Tested on hardware:** model `10` (Attack Shark X6 / R1), reading 100%. Another level still has to be compared.
