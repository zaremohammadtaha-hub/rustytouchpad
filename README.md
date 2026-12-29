# RustyTouchpad

Touchpad gestures for [RustyFiles](https://github.com/gelenmedya/rustyfiles), as a standalone add-on with a launcher to customise
them. Out of the box: three fingers down shows the desktop and three fingers up goes back to the last window you were in; four
fingers up or down change the volume and four fingers right or left change the brightness, both in smooth 1% steps; two fingers
tapped toggle play/pause, three fingers tapped go to the next track and two quick three-finger taps go to the previous one. A
HUD in RustyFiles' compact capsule style sits at the bottom centre of the screen, above the dock, and follows RustyFiles' look
(`look.json`: theme, colours, accent, font, text size, material, watched live). Every gesture of two, three and four fingers —
tap, double tap and the four swipe directions — the tuning, and the HUD's theme, material and position can be changed in the
launcher.

| Gesture (default) | What it does |
|---|---|
| Three fingers swipe down | Show Desktop; the next one brings the windows back in their old order |
| Three fingers swipe up | On the desktop: back to the last window (tab) that was in front |
| Four fingers swipe up / down | Output volume +1% / −1%, gliding smoothly (an upward step lifts the mute) |
| Four fingers swipe right / left | Display brightness +1% / −1% |
| Two fingers tap | Play/pause whatever is playing |
| Three fingers tap | Next track |
| Two quick three-finger taps | Previous track |
| Two-finger swipes (up, down, left, right) | Nothing by default: two fingers stay free for scrolling and gestures of other programs until you give them an action |
| Two-finger double tap | Nothing by default |
| Four fingers tap / double tap | Nothing by default (any action can be given to them) |

Four-finger and two-finger steps are fine: the first fires after 5 mm of travel, then one every 1.5 mm in the locked direction.
A single tap of two, three or four fingers waits the double-tap window (360 ms by default) before its action runs, so a second
tap of the same finger count inside that window can run the double-tap action instead; a double tap runs at once. The gestures
come from the touchpad's raw HID reports, so they work wherever the pointer is, not only over a RustyFiles window. Scrolling,
pinches, five fingers and every other pad gesture are left alone. Set Windows' own three- and four-finger touchpad gestures to
**Nothing** in Settings › Bluetooth & devices › Touchpad, otherwise both act on the same swipe.

## Install

RustyFiles add-ons are plain programs in their own folder. The package is one zip with `rustytouchpad.exe` at the top; it
unpacks into `%LOCALAPPDATA%\rustyfiles-addons\rustytouchpad\<version>\` with `installed.json`
(`{"version":"0.5.0","exe":"rustytouchpad.exe"}`) beside it and a `current` junction that survives updates.

- **From RustyFiles:** once an entry is in the add-on list (see [Publishing](#publishing)), open **Settings › Add-ons**, press
  **Install** on RustyTouchpad, then **Open** (or leave it to start with Windows, below).
- **By hand for your own PC:** unpack the zip into `%LOCALAPPDATA%\rustyfiles-addons\rustytouchpad\0.5.0\`, write the
  `installed.json` above, point a `current` junction at `0.5.0`, and start
  `%LOCALAPPDATA%\rustyfiles-addons\rustytouchpad\current\rustytouchpad.exe`.
- When RustyFiles starts an add-on it passes `--theme <system|light|dark|black> --lang <code>` and sets `RUSTYFILES_LOOK` to
  `look.json`. The add-on follows that file (see [Following look.json](#following-lookjson)). Started any other way (a shortcut,
  or the start-with-Windows entry), it finds `look.json` two folders above its own folder; when there is none it draws in
  Windows' own theme and accent. Unknown arguments are ignored.

### Tray icon

The add-on lives in the notification area (in RustyFiles' own tray, under the overflow chevron unless **Show all tray icons** is
on). **Left-click opens the launcher.** Right-click gives:

- **Open RustyTouchpad…** — opens the launcher (same as a left click, `rustytouchpad.exe --launcher`, or `--send launcher`).
- **Enabled** — turns the gestures on or off.
- **Start with Windows** — adds or removes one `RustyTouchpad` value under
  `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, pointing at `rustyfiles-addons\rustytouchpad\current\rustytouchpad.exe`.
  It is off until you turn it on.
- **Exit** — ends the add-on until it is started again.

The program carries the RustyTouchpad icon (an emerald plate with a dark touchpad slab, three fingertip dots and a down
arrow) embedded in the executable, so Explorer, the taskbar button and Alt+Tab show it; the tray icon and the launcher's
sidebar draw the same mark in RustyFiles' accent colour.

## Launcher: customising the gestures

The launcher is a window of the add-on itself (the same `rustytouchpad.exe`, no second program to install). Everything in it
applies at once to the running add-on and is saved to `%APPDATA%\rustytouchpad\settings.json`. It has four pages, in a sidebar:

### Gestures

Every gesture slot has a dropdown with the same catalogue of actions, grouped:

- **Two fingers:** tap, double tap, swipe up, swipe down, swipe left, swipe right.
- **Three fingers:** tap, double tap, swipe up, swipe down, swipe left, swipe right.
- **Four fingers:** tap, double tap, swipe up, swipe down, swipe left, swipe right.

**Volume up/down and brightness up/down repeat** while you keep swiping in the same direction (one step every *step distance*);
every other action fires **once per swipe**, on its first step (or on its tap). A swipe locks to the first axis the fingers
travel along, so a diagonal or a sideways drift after that does not change the action.

Taps of the same finger count pair into a double tap inside the *double-tap window* (360 ms by default); two-finger, three-finger
and four-finger taps each have their own pending tap, so they never pair with one another. `settings.json` lists all eighteen
slots under `gestures` (`tap2`, `tap2_double`, `two_up`, `two_down`, `two_left`, `two_right`, `tap3`, `tap3_double`, `three_up`,
`three_down`, `three_left`, `three_right`, `tap4`, `tap4_double`, `four_up`, `four_down`, `four_left`, `four_right`).

The actions, gathered from what touchpad-gesture tools on Windows offer (Touch, GestureSign and the like):

| Group | Actions |
|---|---|
| General | Do nothing |
| Desktop & windows | Show desktop, Last window, Next window, Minimize window, Maximize / restore, Close window, Lock the PC |
| Launch | Open RustyFiles, File Explorer, Windows Terminal, Windows Settings, Screenshot |
| Tabs & navigation | Next tab, Previous tab, New tab, Close tab, Reopen closed tab, Back, Forward, Zoom in, Zoom out, Find on page |
| Editing | Copy, Paste, Undo, Redo, Select all |
| Sound, brightness & media | Volume up (step), Volume down (step), Mute / unmute, Brightness up (step), Brightness down (step), Play / pause, Next track, Previous track, Stop media |

Window commands act on the window in front (never on the launcher itself); the tab and editing actions send the usual keyboard
shortcuts to the window in front; media actions send the keyboard's media keys; launching uses ShellExecute (and `ms-settings:` /
`ms-screenclip:` for Windows Settings and Screenshot). None of them needs administrator rights. "Next window" cycles the normal
application windows in z-order.

### Tuning

| Setting | Range | Default |
|---|---|---|
| Swipe start distance (two and four fingers) | 3 – 15 mm | 5 mm |
| Step distance (between steps) | 0.5 – 6 mm | 1.5 mm |
| Three-finger swipe distance | 6 – 24 mm | 12 mm |
| Level step (volume and brightness) | 1 – 10 % | 1 % |
| Longest tap time | 120 – 500 ms | 320 ms |
| Double-tap window (two, three and four fingers) | 150 – 700 ms | 360 ms |

And three switches: **Swap up / down swipe actions**, **Swap left / right swipe actions** (for an inverted or "natural"
direction without remapping every direction), and **Unmute when the volume goes up**.

### Appearance

- **Theme:** `RustyFiles` (follows RustyFiles' look, live), `Windows` (Windows' dark or light theme and accent colour), `Light`,
  `Dark`, `Black` (fixed capsule colours with RustyFiles' accent colour).
- **Material:** `Auto (look)` (from `look.json`), `HyperGlass`, `Glass`, `Solid`, `Mica`, `Acrylic`. There is no real backdrop
  behind a click-through layered capsule, so the glass materials are drawn as translucent, accent-tinted surfaces with a
  brighter sheen and a second inner edge: with `Auto`, `look.json`'s `glass` is HyperGlass, `mica`/`mica_alt` is Mica,
  `acrylic` is Acrylic and `solid` is Solid.
- **Position:** Bottom centre (above the dock, the default), Top centre, Top right, Top left, and **Show the HUD capsule** on/off.
- **Preview:** a live preview of the volume and brightness capsules over a small wallpaper (so translucent materials visibly let
  it show through), drawn by the HUD's own renderer with the chosen theme, material and accent.

### General

**Gestures enabled**, **Start with Windows**, **Reset gestures to defaults**, **Reset all settings**, and the add-on's
version, repository link, where its settings live and what uninstall removes.

Brightness steps always show the add-on's own capsule, the very same one as volume (see
[Follows look.json](#following-lookjson) and [Limitations](#limitations)).

### Commands

A second start asks the running copy for the launcher (`--launcher` / `--settings`) or a sign of life and exits.
`rustytouchpad.exe --send <command>` talks to the running copy over its named pipe (one per Windows session):

| Command | Effect |
|---|---|
| `ping`, `status` | `pong`; `enabled=1 startup=1 hud_theme=auto hud_material=auto hud_position=bottom version=0.5.0` |
| `launcher`, `settings` | Opens the launcher |
| `activate` | Shows the current volume in the HUD |
| `enable`, `disable`, `toggle` | Turns the gestures on or off (saved in the add-on's settings) |
| `trigger <slot>` | Runs a gesture slot's action as if that gesture happened (`tap2`, `tap2_double`, `two_up`, `two_down`, `two_left`, `two_right`, `tap3`, `tap3_double`, `three_up`, `three_down`, `three_left`, `three_right`, `tap4`, `tap4_double`, `four_up`, `four_down`, `four_left`, `four_right`) |
| `action <id>` | Runs any action of the catalogue (`show_desktop`, `volume_up`, `next_track`, `copy`, …) |
| `set <slot> <action id>` | Changes one gesture's action, as the launcher's dropdown does |
| `volume-up`, `volume-down`, `brightness-up`, `brightness-down` | One step of the current level step, as a four-finger swipe does |
| `show-desktop`, `last-window`, `play-pause`, `next`, `prev` | Runs that action |
| `preview volume <0-100> [muted]`, `preview brightness <0-100>` | Shows the HUD without changing anything |
| `mute on`, `mute off` | Mutes or unmutes the default output |
| `startup on`, `startup off`, `startup` | Sets or reports start with Windows |
| `reset` | Resets all settings to their defaults |
| `quit` | Ends the add-on |

## Following look.json

Like the add-on list's **look** rule asks, the HUD and the tray icon follow RustyFiles' look. `look.json` is read at start and
watched while the add-on runs (about once a second), so changing RustyFiles' theme, accent colour, font, text size, language or
material updates the HUD and the tray icon without a restart:

- the theme (`light`, `dark` or `black`) and the palette resolved from it: the capsule uses `colors.card` (gradient top and
  bottom), `colors.text`, `colors.border` and `colors.accent` / `colors.accent_text`; the tray icon uses the accent and accent
  text. On a light theme the capsule is light with dark text, on a dark one it is the card's dark colour with light text, and
  `black` is nearly black;
- the accent colour, for the symbol plate, the level bar and the tray icon;
- the material (`material`: `glass` → HyperGlass, `mica`/`mica_alt` → Mica, `acrylic` → Acrylic, `solid` → Solid);
- the interface font (`font`) for the percent and the text size (`text_percent`, kept between 85% and 125%; the wider number box
  takes its room from the level bar, the capsule stays 220 px wide);
- the language (`language`) for the tray menu: English, Turkish and Persian, English otherwise (the HUD itself has no words).

When there is no `look.json` yet, the add-on draws in the system's own theme instead: dark or light from Windows
(`AppsUseLightTheme`) with Windows' accent colour (`DWM\AccentColor`), as `docs/addons.md` says.

The launcher's own choices (theme, material, position, show) override the look file, as `docs/addons.md` allows ("an add-on may
have its own settings that override these"); with the defaults (`RustyFiles` and `Auto (look)`) it follows `look.json` as it is.

> **About green:** with the defaults the HUD shows the accent and colours of RustyFiles' current theme. With RustyFiles' **sage**
> theme folder (accent `#6FCF97` / `#2F7D4F`, green-tinted cards) the HUD is green; switching RustyFiles to another theme (for
> example **glacier** or **paper** in Settings › Appearance) changes the HUD with it, and the launcher's `Windows`, `Light`,
> `Dark`, `Black` themes and material choices can override it too.

The HUD is a compact capsule in the proportions of RustyFiles' HyperIsland capsule (220 × 36 logical px, fully rounded, at
the bottom centre above the dock, on the monitor the pointer is on), drawn in the add-on's own look: a round accent-tinted
plate with the speaker or the sun, the 7 px level bar across it and the percent at the end, right-aligned; when muted the
speaker has a cross and the bar is empty while the percent still shows the volume. **Volume and brightness show the same
capsule**, the sun only replacing the speaker. It is a layered, click-through, never-activated window (it takes no focus and
no click). It rises into place, its bar glides to the new level with a small overshoot and sinks away shortly after the last
step. There is deliberately no glow, ring or halo around the symbol or the capsule when the level changes. While shown the
capsule keeps itself at the top of the topmost band.

When a brightness step of the laptop's built-in panel makes RustyFiles raise its own HyperIsland brightness capsule in the
same spot (RustyFiles is the shell and HyperIsland is on), the add-on puts that one window away for the moment
(`ShowWindow(SW_HIDE)` on HyperIsland's own window, for about two and a half seconds after the last step), so the add-on's
volume-style capsule is the only one seen and brightness looks exactly like volume. RustyFiles' HyperIsland window is a
single window shared by all its activities; the add-on hides it only while its window region is the compact capsule or not laid
out yet, and RustyFiles shows it normally again on its next activity (a later brightness step, volume or track changed from
its dock, and so on), hidden again if that is another brightness capsule.

## What it touches outside its own folder

- `%APPDATA%\rustytouchpad\settings.json` — the add-on's own settings (all eighteen gesture slots, tuning, HUD
  theme/material/position/show) and whether gestures are enabled. It also reads RustyFiles'
  `%APPDATA%\rustyfiles\settings.toml` (read-only, only when a brightness step happens) to see whether HyperIsland is on.
- RustyFiles' HyperIsland window — while a built-in panel brightness step is being shown and RustyFiles would raise its own
  brightness capsule, the add-on hides that window for a couple of seconds (see above); nothing is changed on disk.
- `%LOCALAPPDATA%\rustytouchpad\rustytouchpad.log` — a small log, cut back when it passes 512 KB.
- `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\RustyTouchpad` — only if you turn **Start with Windows** on.

Nothing is sent over the network. `rustytouchpad.exe --uninstall` (the list entry's `uninstall` argument, run by RustyFiles
just before Remove) removes the Run value, asks the running copy to quit, and deletes the two folders above; RustyFiles then
ends anything left and deletes the add-on folder.

## Limitations

- **Show Desktop is the add-on's own.** RustyFiles' Win+D and the corner button keep their own cycle, so mixing Win+D and the
  three-finger gesture inside one Show Desktop cycle does not restore the windows the other one minimized. The add-on never
  minimizes RustyFiles' own desktop, dock or tray windows, nor tool windows such as other add-ons' HUDs.
- **Brightness changes are heard by everyone.** Windows announces a built-in panel's brightness change to every listener, and
  RustyFiles raises its own HyperIsland brightness capsule for it when RustyFiles is the shell (or owns the shell through
  Windows' `ShellAppRuntime.exe`) and HyperIsland is on (`dock_hyperisland = true`, `desktop_only = false` in
  `%APPDATA%\rustyfiles\settings.toml`). Its capsule looks nothing like the add-on's volume capsule, so the add-on always
  shows its own capsule (the same one as volume) and hides RustyFiles' HyperIsland window for about 2.4 s after the last step.
  This hides that window directly instead of asking RustyFiles, so a future RustyFiles build with another HyperIsland window
  (class, style, frame size or capsule shape) would no longer be matched: the add-on's capsule would then rise together with
  RustyFiles' again, and the add-on's log (and the class, style, frame and region thresholds in `src/rustyfiles.rs`) is where
  to adjust. A DDC/CI monitor's brightness change sends Windows no notification, so nothing else comes up for it. HUD add-ons
  such as RustyIsland may show their own display as well (its is at the top). Volume changes made through Core Audio from
  outside RustyFiles do not trigger RustyFiles' volume HUD.
- **Three fingers up needs the desktop in front.** While an application window is in front the gesture does nothing. If the
  add-on's own Show Desktop is what put the windows away, it brings them all back as before; when the desktop was reached some
  other way (RustyFiles' Win+D, minimized windows), it restores and activates the last normal application window it saw in
  front. It cannot know a browser's individual tabs: "the last tab" is the last window that was active.
- **Media and shortcut actions are sent as keyboard input** (media keys, Ctrl+C/V/Z/Y/A/T/W, Ctrl+Tab, Alt+Left/Right, Ctrl+±, Ctrl+F)
  through Windows, so they work with whatever answers those keys in the window in front — the playing browser tab, a music or
  video player — through Explorer or RustyFiles' shell host. Window commands (minimize, maximize, close, next window) act
  directly on the foreground window instead of sending Win+key shortcuts. Lock the PC runs `rundll32 user32.dll,LockWorkStation`.
- **The launcher is in English**, and its own surface is drawn in the selected HUD theme's light or dark mode and accent.
- **A real precision touchpad is required.** The recognizer (two-, three- and four-finger swipes and taps, the double-tap
  pairing) is tested with unit tests and the raw-input registration is checked on a running copy; a virtual machine or a mouse
  cannot exercise real finger reports.

## Build and try

```powershell
cargo test
cargo build --release
target\release\rustytouchpad.exe --launcher
```

Requires Rust 1.85 or newer and Windows 10/11. The only dependencies are `windows` 0.62 and `serde_json` (see `Cargo.lock`).

## Publishing

For the official list a new add-on needs a public repository of its own, a zip built by that repository's CI from a `vX.Y.Z`
tag and attached to the release by `github-actions[bot]` (`.github/workflows/release.yml` does this for x64 and arm64), the
zip's SHA-256 and size pinned in the entry, and a pull request to `gelenmedya/rustyfiles` adding one entry at the end of
`addons.json`:

```json
{
  "id": "rustytouchpad",
  "name": "RustyTouchpad",
  "version": "0.5.0",
  "license": "MIT",
  "by": "community",
  "author": "zaremohammadtaha-hub",
  "experimental": true,
  "source": "https://github.com/zaremohammadtaha-hub/rustytouchpad",
  "files": {
    "x64": {
      "url": "https://github.com/zaremohammadtaha-hub/rustytouchpad/releases/download/v0.5.0/rustytouchpad-0.5.0-x64.zip",
      "sha256": "40b7cacd10ceaec2e55f45e1da35600c2e208bfee43e82caa8a9e5cbf29a61d4",
      "size": 431835
    },
    "arm64": {
      "url": "https://github.com/zaremohammadtaha-hub/rustytouchpad/releases/download/v0.5.0/rustytouchpad-0.5.0-arm64.zip",
      "sha256": "3ae55b2a5bdd2940148bc3b014684c6aea871eea77756d81a18d0b9314e1a368",
      "size": 414562
    }
  },
  "uninstall": "--uninstall",
  "icon": "https://raw.githubusercontent.com/zaremohammadtaha-hub/rustytouchpad/v0.5.0/assets/rustytouchpad-256.png",
  "summary": "Touchpad gestures for rustyfiles: a launcher to customise every swipe and tap of two, three and four fingers, smooth volume and brightness, HUD themes and materials",
  "description": "Touchpad gestures read straight from the precision touchpad's raw HID reports, with a launcher where every slot is customisable — two-, three- and four-finger taps, double taps and swipes in all four directions (eighteen slots) — and each can run one of some forty actions: Show Desktop, last window, next window, minimise/maximise/close window, lock the PC, open rustyfiles, Explorer, Terminal, Settings or a screenshot, tab and navigation shortcuts, editing, media keys, and smooth volume/brightness steps. Tuning sliders set the swipe distances, the level step (1–10%), tap time and the double-tap window shared by two, three and four fingers, with inverted axes and unmute switches. The HUD capsule sits at the bottom centre (or top/corners) and can use rustyfiles' look.json live (theme, colours, accent, font, text size, material), the Windows theme, or Light/Dark/Black, with Auto, HyperGlass, Glass, Solid, Mica or Acrylic materials and a live preview. Volume and brightness show the same capsule; when rustyfiles is the shell and its HyperIsland is on, a built-in panel brightness step puts rustyfiles' own HyperIsland capsule away for the moment so only this capsule is seen. It sends nothing over the network and asks for no administrator rights.",
  "usage": "Install it, then Open it or click its tray icon to open the launcher. On the Gestures page pick an action for every tap, double tap and swipe of two, three and four fingers; on Tuning change the distances, the step size and the tap times; on Appearance choose the HUD's theme, material and position; on General turn on Start with Windows or reset the settings. Everything applies at once. Two-finger swipes, two-finger double tap and four-finger double tap do nothing until you give them an action, so two-finger scrolling keeps working. Set Windows' own 3- and 4-finger touchpad gestures to Nothing so they do not act on the same swipes. --uninstall removes the start-with-Windows entry and the add-on's own settings and log.",
  "screenshots": [
    "https://raw.githubusercontent.com/zaremohammadtaha-hub/rustytouchpad/v0.5.0/assets/launcher-gestures.png",
    "https://raw.githubusercontent.com/zaremohammadtaha-hub/rustytouchpad/v0.5.0/assets/launcher-tuning.png",
    "https://raw.githubusercontent.com/zaremohammadtaha-hub/rustytouchpad/v0.5.0/assets/launcher-appearance.png",
    "https://raw.githubusercontent.com/zaremohammadtaha-hub/rustytouchpad/v0.5.0/assets/hud-volume.png"
  ]
}
```

Before opening the pull request, try the entry in a test copy: point RustyFiles at your own list with
`RUSTYFILES_ADDONS_MANIFEST=<path to your addons.json>`, together with `RUSTYFILES_CONFIG_DIR=<an empty folder>` and
`RUSTYFILES_MULTI_INSTANCE=1`, and run `cargo test -p rf-app --lib addons_page` in the RustyFiles repository.

## Credits

The Precision Touchpad HID decoding is adapted from [Touch](https://github.com/SumirSeth/touch) by Sumir Seth (MIT), and the
launcher's gesture/action/tuning set was shaped after what Touch and [GestureSign](https://github.com/TransposonY/GestureSign)
offer. The Show Desktop rules follow RustyFiles' own Show Desktop by A-zer Guzel (gelenmedya, MIT). See `THIRD_PARTY_NOTICES.md`.
