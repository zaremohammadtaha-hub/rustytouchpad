# RustyTouchpad

Touchpad gestures for [RustyFiles](https://github.com/gelenmedya/rustyfiles), as a standalone add-on: three fingers down shows
the desktop and three fingers up goes back to the last window you were in; four fingers up or down change the volume and four
fingers right or left change the brightness, both in smooth 1% steps; two fingers tapped toggle play/pause, three fingers
tapped go to the next track and two quick three-finger taps go to the previous one. A HUD in RustyFiles' compact capsule style
sits at the bottom centre of the screen, above the dock, and follows RustyFiles' look (`look.json`: its theme's card, text,
border and accent colours, font and text size, watched live); the tray icon's menu turns the gestures on or off, starts the
add-on with Windows, or exits.

| Gesture | What it does |
|---|---|
| Three fingers swipe down | Show Desktop; the next one brings the windows back in their old order |
| Three fingers swipe up | On the desktop: back to the last window (tab) that was in front |
| Four fingers swipe up / down | Output volume +1% / −1%, gliding smoothly (an upward step lifts the mute) |
| Four fingers swipe right / left | Display brightness +1% / −1% |
| Two fingers tap | Play/pause whatever is playing |
| Three fingers tap | Next track |
| Two quick three-finger taps | Previous track |

Four-finger steps are fine: the first fires after 5 mm of travel, then one every 1.5 mm in the locked direction (up/down for
the volume, left/right for the brightness). The gestures come from the touchpad's raw HID reports, so they work wherever the
pointer is, not only over a RustyFiles window. Two-finger scrolling and every other pad gesture is left alone. Set Windows' own
three- and four-finger touchpad gestures to **Nothing** in Settings › Bluetooth & devices › Touchpad, otherwise both act on the
same swipe.

## Install

RustyFiles add-ons are plain programs in their own folder. The package is one zip with `rustytouchpad.exe` at the top; it
unpacks into `%LOCALAPPDATA%\rustyfiles-addons\rustytouchpad\<version>\` with `installed.json` (`{"version":"0.1.0","exe":"rustytouchpad.exe"}`)
beside it and a `current` junction that survives updates.

- **From RustyFiles:** once an entry is in the add-on list (see [Publishing](#publishing)), open **Settings › Add-ons**, press
  **Install** on RustyTouchpad, then **Open** (or leave it to start with Windows, below).
- **By hand for your own PC:** unpack the zip into `%LOCALAPPDATA%\rustyfiles-addons\rustytouchpad\0.1.0\`, write the
  `installed.json` above, point a `current` junction at `0.1.0`, and start
  `%LOCALAPPDATA%\rustyfiles-addons\rustytouchpad\current\rustytouchpad.exe`.
- When RustyFiles starts an add-on it passes `--theme <system|light|dark|black> --lang <code>` and sets `RUSTYFILES_LOOK` to
  `look.json`. The add-on follows that file (see [Following look.json](#following-lookjson)). Started any other way (a shortcut,
  or the start-with-Windows entry), it finds `look.json` two folders above its own folder; when there is none it draws in
  Windows' own theme and accent. Unknown arguments are ignored.

### Tray menu

The add-on lives in the notification area (in RustyFiles' own tray, under the overflow chevron unless **Show all tray icons** is
on). Left-click shows the current volume in the HUD. Right-click gives:

- **Enabled** — turns the gestures on or off.
- **Start with Windows** — adds or removes one `RustyTouchpad` value under
  `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, pointing at `rustyfiles-addons\rustytouchpad\current\rustytouchpad.exe`.
  It is off until you turn it on.
- **Exit** — ends the add-on until it is started again.

### Commands

A second start just asks the running copy for a sign of life and exits. `rustytouchpad.exe --send <command>` talks to the
running copy over its named pipe (one per Windows session):

| Command | Effect |
|---|---|
| `ping`, `status` | `pong`; `enabled=1 startup=1 version=0.1.0` |
| `activate` | Shows the current volume in the HUD |
| `enable`, `disable`, `toggle` | Turns the gestures on or off (saved in the add-on's settings) |
| `volume-up`, `volume-down` | One 1% volume step, as a four-finger swipe does |
| `brightness-up`, `brightness-down` | One 1% brightness step, as a four-finger swipe does |
| `show-desktop` | Toggle Show Desktop, as three fingers down do |
| `last-window` | Back to the last window, as three fingers up do |
| `play-pause`, `next`, `prev` | Sends the media key, as the two- and three-finger taps do (`prev` sends two three-finger taps) |
| `preview volume <0-100> [muted]`, `preview brightness <0-100>` | Shows the HUD without changing anything |
| `mute on`, `mute off` | Mutes or unmutes the default output |
| `startup on`, `startup off`, `startup` | Sets or reports start with Windows |
| `quit` | Ends the add-on |

## Following look.json

Like the add-on list's **look** rule asks, the HUD and the tray icon follow RustyFiles' look. `look.json` is read at start and
watched while the add-on runs (about once a second), so changing RustyFiles' theme, accent colour, font, text size or language
updates the HUD and the tray icon without a restart:

- the theme (`light`, `dark` or `black`) and the palette resolved from it: the capsule uses `colors.card` (gradient top and
  bottom), `colors.text`, `colors.border` and `colors.accent` / `colors.accent_text`; the tray icon uses the accent and accent
  text. On a light theme the capsule is light with dark text, on a dark one it is the card's dark colour with light text, and
  `black` is nearly black;
- the accent colour, for the symbol plate, the level bar and the tray icon;
- the interface font (`font`) for the percent and the text size (`text_percent`, kept between 85% and 125%; the wider number box
  takes its room from the level bar, the capsule stays 220 px wide);
- the language (`language`) for the tray menu: English, Turkish and Persian, English otherwise (the HUD itself has no words).

When there is no `look.json` yet, the add-on draws in the system's own theme instead: dark or light from Windows
(`AppsUseLightTheme`) with Windows' accent colour (`DWM\AccentColor`), as `docs/addons.md` says.

> **About green:** the HUD shows the accent and colours of RustyFiles' current theme. With RustyFiles' **sage** theme folder
> (accent `#6FCF97` / `#2F7D4F`, green-tinted cards) the HUD is green; switching RustyFiles to another theme (for example
> **glacier** or **paper** in Settings › Appearance, or a theme without a folder) changes the HUD with it.

The HUD is the same compact capsule RustyFiles' HyperIsland draws for volume and brightness (220 × 36 logical px, fully rounded,
bottom centre above the dock, on the monitor the pointer is on): a round accent-tinted plate with the speaker or the sun, the
7 px level bar across it and the percent at the end, right-aligned; when muted the speaker has a cross and the bar is empty while
the percent still shows the volume. It is a layered, click-through, never-activated window (it takes no focus and no click). It
rises into place, its bar glides to the new level with a small overshoot (1% steps for both volume and brightness, so the
numbers move smoothly), and sinks away shortly after the last step. There is deliberately no glow, ring or halo around the
symbol or the capsule when the level changes. While shown the capsule keeps itself at the top of the topmost band, so on a
brightness change it lies over RustyFiles' own capsule in the same spot.

## What it touches outside its own folder

- `%APPDATA%\rustytouchpad\settings.json` — the add-on's own setting (`enabled`).
- `%LOCALAPPDATA%\rustytouchpad\rustytouchpad.log` — a small log, cut back when it passes 512 KB.
- `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\RustyTouchpad` — only if you turn **Start with Windows** on.

Nothing is sent over the network. `rustytouchpad.exe --uninstall` (the list entry's `uninstall` argument, run by RustyFiles
just before Remove) removes the Run value, asks the running copy to quit, and deletes the two folders above; RustyFiles then
ends anything left and deletes the add-on folder.

## Limitations

- **Show Desktop is the add-on's own.** RustyFiles' Win+D and the corner button keep their own cycle, so mixing Win+D and the
  three-finger gesture inside one Show Desktop cycle does not restore the windows the other one minimized. The add-on never
  minimizes RustyFiles' own desktop, dock or tray windows, nor tool windows such as other add-ons' HUDs.
- **Brightness changes are heard by everyone.** Windows announces a laptop panel's brightness change to every listener, so on a
  brightness step RustyFiles' HyperIsland capsule comes up in the same place and HUD add-ons such as RustyIsland may show their
  own display too. RustyFiles' capsule is the same size in the same spot and the add-on's capsule stays above it, so normally
  only the add-on's is seen there (if the dock is moved, resized or not at the bottom, the fixed 73 px lift no longer lines up
  exactly); RustyIsland's is its own, at the top. Volume changes made through Core Audio from outside RustyFiles do not trigger
  RustyFiles' volume HUD.
- **Three fingers up needs the desktop in front.** While an application window is in front the gesture does nothing. If the
  add-on's own Show Desktop is what put the windows away, it brings them all back as before; when the desktop was reached some
  other way (RustyFiles' Win+D, minimized windows), it restores and activates the last normal application window it saw in
  front. It cannot know a browser's individual tabs: "the last tab" is the last window that was active.
- **Media taps send the keyboard's media keys** (play/pause, next, previous) through Windows, so they work with whatever answers
  those keys on this PC — the playing browser tab, a music or video player — through Explorer or RustyFiles' shell host.
- **A real precision touchpad is required.** The recognizer (swipes, taps and the double three-finger tap) is tested with unit
  tests and the raw-input registration is checked on a running copy; a virtual machine or a mouse cannot exercise real finger
  reports.

## Build and try

```powershell
cargo test
cargo build --release
target\release\rustytouchpad.exe --theme dark --lang en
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
  "version": "0.1.0",
  "license": "MIT",
  "by": "community",
  "author": "zaremohammadtaha-hub",
  "experimental": true,
  "source": "https://github.com/zaremohammadtaha-hub/rustytouchpad",
  "files": {
    "x64": {
      "url": "https://github.com/zaremohammadtaha-hub/rustytouchpad/releases/download/v0.1.0/rustytouchpad-0.1.0-x64.zip",
      "sha256": "17de27c31307f246e6c78d13a399d350c433bd9aa1f9e288ec97adcfdffaca7f",
      "size": 244338
    },
    "arm64": {
      "url": "https://github.com/zaremohammadtaha-hub/rustytouchpad/releases/download/v0.1.0/rustytouchpad-0.1.0-arm64.zip",
      "sha256": "9c8d34f22d1e3e6658826e4f15b94a3de22f98c05728724f16f748a212d21b3b",
      "size": 233639
    }
  },
  "uninstall": "--uninstall",
  "icon": "https://raw.githubusercontent.com/zaremohammadtaha-hub/rustytouchpad/v0.1.0/assets/rustytouchpad-256.png",
  "summary": "Touchpad gestures for RustyFiles: desktop, last window, smooth 1% volume and brightness, media taps",
  "description": "Reads your precision touchpad's reports directly: three fingers down for Show Desktop and three fingers up to go back to the last window, four-finger swipes for smooth 1% volume and brightness steps, two-finger tap for play/pause, three-finger taps for next and previous track. Its bottom-centre HUD capsule follows RustyFiles' look (look.json: theme colours, accent, font, text size, language) and falls back to the Windows theme. Sends nothing over the network.",
  "usage": "Start it with Open (or turn on Start with Windows in its tray menu). Set Windows' own 3- and 4-finger touchpad gestures to Nothing so they do not act on the same swipes. Right-click the tray icon to turn the gestures on or off or to exit. The HUD takes RustyFiles' current theme's colours, accent and font; switch the theme in RustyFiles to change it.",
  "screenshots": ["https://raw.githubusercontent.com/zaremohammadtaha-hub/rustytouchpad/v0.1.0/assets/hud-volume.png"]
}
```

Before opening the pull request, try the entry in a test copy: point RustyFiles at your own list with
`RUSTYFILES_ADDONS_MANIFEST=<path to your addons.json>`, together with `RUSTYFILES_CONFIG_DIR=<an empty folder>` and
`RUSTYFILES_MULTI_INSTANCE=1`, and run `cargo test -p rf-app --lib addons_page` in the RustyFiles repository.

## Credits

The Precision Touchpad HID decoding is adapted from [Touch](https://github.com/SumirSeth/touch) by Sumir Seth (MIT). The Show
Desktop rules follow RustyFiles' own Show Desktop by A-zer Guzel (gelenmedya, MIT). See `THIRD_PARTY_NOTICES.md`.
