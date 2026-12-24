# Changelog

The section of a version is shown in the app and on the page of its release, so it is for users: plain text with `-` lists. The first line of a section is exactly `## <version>`.

## 0.2.0

Second public beta, for Windows 10 and 11. Things can still change or go wrong. Please report what you find at https://github.com/BirdRa1n/DeskHub/issues

What is new

- 24 themes instead of four palettes, and one of them is made from your own color. Choose light, dark or as the system, and one of six backgrounds, one with high contrast.
- A new page, Computer, with the load, memory, NVIDIA graphics cards and disks, and their temperatures. It only reads. The temperatures of the processor and the motherboard need the helper.
- A calmer dashboard, with the numbers that matter most and a card for each device. The drawings show the lights of the device.
- New drawings for coolers, light strips, microphones and displays.
- Devices now say whether they are on the USB cable or wireless. A device on USB opens with its lights.
- The guide of the first start also asks for the language.

What is fixed

- A keyboard put back on its cable no longer looks wireless for minutes.
- The DAREU EM901X no longer shows a false 100% just after its cable is connected, or that it charges after the cable is gone.

Good to know

- This beta is only for Windows. There is not enough known yet about how DeskHub works on Linux and macOS.
- The installer has no Windows code signature yet, so SmartScreen can warn about it.
- Close OpenRGB, SignalRGB or the program of the maker before you control the same lights here.
- The page Computer was tried on one computer, with an NVIDIA RTX 4060. Graphics cards of other makers are not shown there yet.
- Many devices were never tried on real hardware. The list of devices says which ones were: https://birdra1n.github.io/DeskHub/devices.html

Thank you

- @EduPDX, for everything new in this version: the themes, the page Computer, the new dashboard and drawings, the state of cable and wireless, and the tests with an Attack Shark K86 and a DAREU EM901X.
- @BirdRa1n, who created DeskHub and maintains it.
- krisgfx9, for Wireless-Device-Battery-Monitor. Most battery drivers come from it.
- Adam Honse (CalcProgrammer1) and the contributors of OpenRGB, for the light controllers.
- dniminenn, for sharkfin and what it knows about Rongyuan keyboards.
- The contributors of LibreHardwareMonitor, for the sensors and fans.
- namazso, for PawnIO and its modules.

## 0.1.0

First public beta, for Windows 10 and 11. Things can still change or go wrong. Please report what you find at https://github.com/BirdRa1n/DeskHub/issues

What it does

- Battery levels, history, alerts and learned battery life.
- Lights of keyboards, mice, controllers, motherboards, memory modules and graphics cards.
- Lights of about 1000 more USB devices with the controllers of OpenRGB, turned on for each device. Not tested with them yet.
- Fan speeds and curves on NVIDIA graphics cards and on the motherboards known to work, for now the ASRock B550M Legendary. Other motherboards only show them.
- Effects for the whole desk, and profiles.
- English, Portuguese, Spanish and German.
- An installer in the look of the app, where you choose the folder and the language.
- Updates from inside the app.

Good to know

- This beta is only for Windows. There is not enough known yet about how DeskHub works on Linux and macOS.
- The installer has no Windows code signature yet, so SmartScreen can warn about it.
- Close OpenRGB, SignalRGB or the program of the maker before you control the same lights here.
- Many devices were never tried on real hardware. The list of devices says which ones were: https://birdra1n.github.io/DeskHub/devices.html

Thank you

- @BirdRa1n, who created DeskHub and maintains it.
- @EduPDX, for the battery and lights of the DAREU EM901X, for repairing the build of the window on Windows, and for tests with an ASUS motherboard and Asgard memory.
- krisgfx9, for Wireless-Device-Battery-Monitor. Most battery drivers come from it.
- Adam Honse (CalcProgrammer1) and the contributors of OpenRGB, for the light controllers.
- dniminenn, for sharkfin and what it knows about Rongyuan keyboards.
- The contributors of LibreHardwareMonitor, for the sensors and fans.
- namazso, for PawnIO and its modules.
