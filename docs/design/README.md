# Design

The window should look at home on Windows first. On macOS it uses the same layout with the system's own title bar.

## Decisions

- **Two designs for the window**, chosen in the settings. *Panel* shows every device in one list, with a sidebar. *Stage* shows one device at a time and fills the window. Both show the same data and use the same colors.
- **24 themes**, chosen in the settings: Graphite is the default, and the last one is made from a color of the user. Each has a light and a dark form. The system decides which one is used, unless the user chose one. Six grounds go with any theme.
- **A guide at the first start**, in the window itself, so it is the same on every system.
- **A tray panel** that can be turned on in the settings: a click on the icon beside the clock opens a small panel, a double click the window.

| Part | State |
|---|---|
| Palettes and their choice | Done |
| Panel, with the new layout | Done |
| Stage, and the choice between both | Done |
| Guide of the first start | Done, seen only on macOS with made-up devices |
| Tray panel | Done, but its icon is only on Windows, where nobody tried it yet |

Panel and Stage were seen on macOS with made-up devices, in light and dark and in the smallest window, before the themes were added. With them they were used on one computer with Windows 11 and real devices.

## Panel and Stage

- Both use the same pages, texts and requests. `main.rs` draws the frame of Panel, `stage.rs` the frame of Stage. A page builds its parts once, and each design arranges them.
- A choice takes effect at once and keeps the open page. The agent stores it with the other settings.
- Stage has a title that fills the width, one subject below it, a column with its numbers and choices, and a row at the bottom to go to the next one. It opens with the device that needs the user most.
- Where a page is higher than the window, it scrolls. The row at the bottom always stays in view.
- Stage uses the bold weight of the system's font. It needs no font of its own.

## The first start

- `guide.rs` shows three steps in place of the pages: the devices as they are found, the design and the colors, and what happens on its own. The last one has the start with the system, the tray panel, notifications, updates and the service for the inside of the computer, each only where the system has it.
- The rows are the same as in the settings and take effect at once. Skipping keeps what is chosen. Escape goes back one step.
- Only a new user gets it. It comes back at the next start until it was finished or skipped. Who updates from an older version does not see it.
- The next step comes 48 px from the right, the one before from the left. The title, the marks and the buttons keep their places.

## Tray panel

- It is 324 px wide and as high as its content. With more than 6 devices the list scrolls and shows half of the next row.
- It opens in the corner of the clock on the main screen, 12 px from the edges, on the side where the taskbar is.
- It looks the same with both designs: the colors of Panel in the chosen palette.
- Devices with a battery come first by what needs the user. The two tiles show the lights and the fans, and are left out where there are none.
- It only shows and leads on: a device, a tile and the settings icon open the window on their page and close the panel.
- On a Mac it opened in about half a second when nothing else was open, and in 0.2 s beside an open window. On Windows this was not measured.
- It is off until the user turns it on, because it changes what a click on the icon does.

## The top of the window

- macOS: the title bar is hidden. The three buttons are in the sidebar, in place of the name. In Stage they are left of the pages. Without the sidebar they are followed by its button and by the title, in one row.
- Windows: the window draws its own buttons at the right. Without the sidebar, its button is at the left of the same row.
- Linux keeps the title bar of the system.
- The title of a page stays in place while the page scrolls.

## Motion

- `motion.rs` has one spring for everything. It does not swing, covers 95% of its way in 0.24 s and can turn around at any moment.
- The sidebar leaves to the left as a whole. Its button, the title and the page go along.
- Colors go from what is shown to the new ones, also between light and dark. When the design changes, the old one fades out, the ground changes its color and the new one fades in.
- The ground of a chosen entry glides to the next one: in the sidebar, in the top bar and the film of Stage and in every row of choices. `glide` in `widgets.rs` draws it below the entries. The text changes its color on the way.
- The knob of a switch slides and its colors change along.
- Another page fades in and comes up by 8 px. The tabs of a device change without that.
- In Stage another device comes from its side of the film, and the one before goes to the other side. The first name is almost gone when the second one appears, so nobody reads two at once. The device that leaves is only a picture. The new one takes no clicks of the mouse until it has almost stopped, as a control that moves could send the wrong effect.
- The level of a battery counts to its new value, and the bar goes along.
- Another range stretches or compresses the time of the history. The words below the chart fade in.
- The choices of a fan unfold below its row and fold up again. Another mode changes their height the same way. While two fans are open for a moment, only the one that opens can be changed.
- The line of a fan curve goes over to its new shape. A point that is dragged stays below the mouse, without any delay.
- The preview of an effect draws every frame of the screen for 6 s. It only starts when the user asks for it. What the device itself gets does not change.
- A notice or an error makes room for itself and gives it back when it is gone. One that is there when a page opens does not move. While it leaves it still says the same, but it takes no clicks.
- The settings of an effect unfold and fold up one by one, as far as the effect has them. With one effect for all devices, all of them do.
- A device on the desk is lifted while it is held and stays below the mouse. It can be pulled a little over the edge and settles on the desk when it is dropped. Its place is sent once, after that, as before.
- What can be clicked gets a faint ground below the mouse and a stronger one while it is pressed. The stronger one comes at once, so a short click can be seen, and goes slowly. `touch` in `widgets.rs` draws it. The buttons of the window on Windows keep the look of the system.
- The bar and the number of a download go to each new percent instead of jumping there.
- The tray panel comes 12 px from the side of the taskbar and leaves the same way within 0.3 s. While it leaves it does not react to clicks.
- Every menu and every page has an id of its own. Without it a motion would go on from the page before.
- A motion follows a choice of the user or a change that matters, and it ends. A window at rest draws nothing.
- Nothing moves when the system asks for less motion. This is read when the window opens.
- On a Mac with 60 Hz the frames of the sidebar and of a change of look came every 16.7 ms, 6 of 334 later than that, with 5 ms of CPU for each. A tour through pages, ranges, fans, devices of Stage and the preview had 11 late frames of 992, the worst one after 43 ms, with 4.4 ms of CPU for each.
- Later, on battery, the same Mac gave every window 30 frames per second, this version and the one before. A tour through notices, the desk, effects and a download took 6 ms of CPU for each frame, 95% of them less than 9 ms. 7 of 640 took more than the 16.7 ms that 60 frames per second allow, when a page or design appeared. The frames of these motions were not seen at 60 Hz.
- A window that is covered draws nothing. Its motion goes on when it can be seen again. Windows and faster screens were not measured.

## App icon

The icon is the letter D, which is also a gauge: the white part is the charge that is left. The sources are in `assets/icon`.

| File | Use |
|---|---|
| `icon.svg` | Windows, from 40 px on, and Linux |
| `icon-16.svg`, `icon-20.svg`, `icon-24.svg`, `icon-32.svg` | Windows and Linux, drawn on whole pixels for these sizes |
| `AppIcon.icon` | macOS. Icon Composer opens it, and the system makes the light, dark, clear and tinted forms from it |

`assets/icon.ico` holds the Windows drawings at 16, 20, 24, 32, 40, 48, 64 and 256 px. The programs, the installer and the icon beside the clock use it. After a change of a drawing, it has to be made again.

`AppIcon.icon` compiles with `actool` of Xcode 27.3, but nothing uses it yet, because there is no app bundle for macOS. The new icon was not seen on Windows yet.

Linux takes the icon by its name, `deskhub`, from `assets/linux/deskhub.desktop` and from the `app_id` of the window. A package has to install that file in `share/applications`, `icon.svg` as `share/icons/hicolor/scalable/apps/deskhub.svg` and each small one as `share/icons/hicolor/<size>x<size>/apps/deskhub.svg`. There is no package yet, and nobody tried it on Linux.

## Tokens

The values are in `crates/hub-ui/src/theme.rs`, in light and in dark. Four palettes have every value written down. The others are made from six colors, see `Base` there, and a value moves toward black or white until it can be read. A test checks the contrast of all of them.

| Token | Use |
|---|---|
| `background` | Behind everything. In Stage also behind what Panel puts on cards |
| `sidebar` | The sidebar of Panel |
| `surface` | Cards and rows |
| `fill` | Quiet buttons, options and the empty part of a bar |
| `border` | Edges of cards and controls, and lines between rows |
| `text`, `text_muted` | Text, and what is less important |
| `accent`, `on_accent` | The main action, what is chosen or switched on, sliders and downloads, and the text on them. In Panel with Graphite it is the orange of the app icon |
| `quiet_accent` | Levels, charts and icons. The same as `accent`, except in Panel with Graphite: there it stays gray, because a low battery is shown in a similar orange |
| `warning`, `warning_subtle`, `on_warning` | What needs the user, the notice about it, and the text on that notice |
| `warning_strong`, `warning_fill` | The bar and the chart of a low battery, and the empty part of that bar |
| `charging` | The bar of a battery that charges |
| `device_body` | Inside the drawing of a device |
| `map`, `on_map` | The desk with the devices, and the text on it. Dark in every palette, so that the lights stand out |

Text has a contrast of at least 4.5:1 on every ground where it is used. In Stage, muted text is only used on the background.

The lights of a device always show their real color, never one of the palette.

## Components

- `widgets.rs` has what both designs use: `button`, `quiet_button`, `segments`, `option`, `switch`, `slider`, `card`, `group`, `caption`, `Notice`, `room`, `notices`, `touch`, `progress`, `settings_row`, `level_bar` and `drawing`.
- `motion.rs` has the spring and the way from one look to another.
- `tray_panel.rs` has the panel beside the clock.
- `stage.rs` has what only Stage uses: `Scene`, `big`, `halves`, `choices`, `column_row` and `cell`.

They only draw. The state stays in the window.
