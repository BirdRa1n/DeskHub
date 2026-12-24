# Design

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
