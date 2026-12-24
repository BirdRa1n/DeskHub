# Fans and temperatures

`crates/hub-fans` reads the fans and temperatures inside the computer and controls the fans. It runs only in `hub-helper`, on Windows. `control.rs` decides and knows no hardware; the other files reach it.

- **Motherboard:** Nuvoton NCT6779D to NCT6799D, known by the identification of the chip. Registers and order of the steps from `LpcIO.cs` and `Nct677X.cs` of LibreHardwareMonitor.
- **Processor:** AMD from family 17h (Ryzen) and Intel, one temperature each. From `Amd17Cpu.cs` and `IntelCpu.cs` of LibreHardwareMonitor.
- **Graphics card:** NVIDIA, through NVML, the documented library of its driver. Nothing goes over I2C.
- **Origin:** LibreHardwareMonitor, MPL-2.0, at the commit in [README.md](README.md). Written again in Rust.

The motherboard and the processor need [PawnIO](https://pawnio.eu), which the user installs. `modules` has its signed modules `LpcIO`, `AMDFamily17` and `IntelMSR` as they are in release 0.2.12 of [PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) (LGPL-2.1, commit `b232c3aa73273dd5c5674a31719f309569a6ff15`). They only open the ports and registers of these chips.

## What may be changed

- A motherboard fan only when the board **and** its chip are in `BOARDS` in `nct.rs`. Add one after reading it (`examples/sensors.rs`) and trying a fan (`examples/try_fan.rs`) on that hardware. All others are read only.
- A graphics card fan when the driver gives a range for its speed and still controls the fan itself.
- `hub-helper` takes a fan, a percentage or a curve, and a sensor, all by name. Never a register or a raw value. It checks them again, whoever asks.

## What keeps the computer cool

The helper runs the curves itself, every 2 seconds, so they do not depend on the agent or the window.

| What happens | What the helper does |
|---|---|
| Less than 30% is asked, or less than the card allows | Uses the minimum |
| The processor reaches 90 °C or the card 85 °C | Full speed for every controlled fan, until it is 5 °C cooler |
| A temperature that the fan depends on is lost, 3 times in a row | Back to the computer, tried again after a minute |
| The fan turned and then stands still, 3 times in a row | Back to the computer, until the user chooses again |
| Another program changes the fan | Leaves it to the computer, until the user chooses again |
| The agent says nothing for 30 seconds | Back to the computer |
| The computer is about to sleep | Back to the computer; the agent sends its choices again afterwards |
| The service stops, or the computer shuts down | Back to the computer first |
| The helper crashes or hangs | Windows starts it again, and it gives the fans back before anything else |

- How a fan was before is noted before it is changed, in a part of the registry that Windows forgets when it shuts down. The chip forgets then too.
- A fan slows down only after 3 °C less, so it does not waver.
- The helper does not end while it controls a fan.
- If Windows itself stops, nobody runs the curve: a motherboard fan keeps its last speed until the computer restarts, and the processor still protects itself by slowing down.

## Beside other programs

- The motherboard chip is used under `Global\Access_ISABUS.HTP.Method`, and AMD temperatures under `Global\Access_PCI`. Other monitoring programs use the same locks.
- The search for lights on memory also uses the configuration of that chip. In the helper it never runs at the same time.
- While OpenRGB, SignalRGB, Fan Control, Argus Monitor or SpeedFan runs, nothing is read or changed, and the window says so.

## Tests

The tests use a simulated chip with banks, locks and faults, and cover every row of the table but the restart by Windows itself. The part for NVIDIA cards has no simulated driver.

**Tested on hardware:** on an ASRock B550M Legendary (NCT6796D-R, `D42A`) with a Ryzen 5 5600X and an RTX 5070. Three of the seven connectors have a fan, at about 2600, 1730 and 1800 rpm, steady over 20 seconds. The processor showed 66 to 67 °C and the board 39 °C, not compared with another program yet. The card agrees with `nvidia-smi`, which asks the same driver.

On that board, connector 5 was set from 100% to 70% for 12 seconds with `examples/try_fan.rs`: it slowed from about 1800 to 1430 rpm, and was back at 100% and 1800 rpm within 4 seconds of being given back. The other connectors use the same steps but were not tried.

The same fan was then controlled through the installed service. It followed a curve by the processor (74% at 54 °C, 68% at 46 °C). When the agent was killed, the fan went back to the BIOS within 30 seconds; a new agent took it again, and when that one quit normally the fan went back at once. Sleep, a crash of the service, the temperature limit and the fans of graphics cards were not tried on hardware.
