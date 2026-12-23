# Xenta (mice on 2.4 GHz receivers and cables)

- **Origin:** `src/drivers/misc_mice.cpp` and `xenta_protocol.cpp` in Wireless-Device-Battery-Monitor.
- **Enabled IDs:** `1D57:FA60`, `FA61` and the cables `FA55`, `2155`, `2015` and `212C`, usage page `000A`. The reference counts `FA61` as a receiver. An X6 also showed up with it on a computer whose receiver is `FA60`, most likely on its cable. The state in the frames decides, not the ID.
- **Listen only.** The receiver broadcasts `[03][model][40 or 41][state][level]` about every 2 s.
- State `2` = full on external power, `3` = charging. The level is frozen meanwhile, so the last one from before is kept (`2015` is the exception).
- The model byte joins a cable and a receiver into one mouse (`xenta:<model>`). Two mice of one model count as one.
- Models `10` and `B3` report tens (0 to 10). Model `00` uses tiers and is not ported yet: its level shows as unknown.
- Every link-up starts with a false 100%, so a reading needs two equal frames in a row.
- **Tested on hardware:** model `10` (Attack Shark X6 / R1), reading 100%. Another level and the mouse on its cable still have to be checked.
