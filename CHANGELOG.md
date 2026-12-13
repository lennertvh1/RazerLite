# Changelog

## 2.2.0

- **New: Keychron keyboards** (both apps). Every Keychron keyboard with QMK/VIA firmware (415 models, including the K Pro, Max and HE series) gets a Lighting page: effect, brightness, speed and colour, stored in the keyboard. Talks the VIA protocol; which settings a model has comes from the official VIA definitions.
- **Keychron, like Keychron Launcher**: remap every key on every layer (Mac, Mac Fn, Windows, Windows Fn) on a drawing of your keyboard, with letters, F-keys, media, mouse, layer keys, lighting keys, macros, Keychron's own keys, modifier combos, hold-for-modifier and hold-for-layer keys; knobs; macros (text, key taps, holds and waits); and on newer Keychron firmware also report rate, debounce, N-key rollover and wireless sleep timers. Everything is stored in the keyboard.
- **New: audio mixer (like SteelSeries Sonar)** in the cross-platform app: virtual Game, Chat and Media outputs with your own names, a volume and mute per output, ChatMix, and the mix played on the headset or speakers you pick (a connected device shows a “Mixer” badge). Can be switched off completely, which puts your default output back. On Windows only the free VB-CABLE is needed (downloaded and installed from the app) for Game; chat and music apps are sorted by app instead: RazerLite sends them straight to the headset and sets their volume. VB-CABLE A+B (donationware) optionally gives Chat and Media their own devices too; Linux uses PipeWire/PulseAudio with nothing to install.
- **New: Fractal Design Scape headset** (both apps), wired or through its dongle: battery, EQ preset 1–3 (numbered like the lights on the headset), mic noise cancelling, sidetone level, lighting on/off and mic mute status. **EQ editor**: a graph with up to five points per preset that you drag around (frequency and gain), scroll on for width, double-click to add; filter types peak, shelves, low/high pass, notch and band pass, with exact values below the graph (presets are shown as Preset 1–3, like the lights on the headset); you hear changes while you edit, and Save stores them in the headset. Lighting effects stay in Fractal's Adjust app. Turning the headset on is picked up within a few seconds, and changes made with the headset's own buttons show up in the window within two seconds.
- Keychron keyboards that can't be controlled (no cable, Bluetooth only, or non-VIA firmware) are listed with the reason instead of being left out.
- **New: RazerLite for Windows, macOS and Linux.** A new app (Tauri + Rust) with installers: a setup for Windows, a .dmg for macOS, and .deb, .rpm and AppImage packages for Linux. Same interface, same settings file.
- The new app compiles OpenRazer's own protocol code (razerchromacommon.c) instead of a translation, so every device gets exactly the commands the Linux driver sends.
- Linux packages install a udev rule so RazerLite can talk to Razer devices without root.
- Button remapping on all three systems: a low-level hook on Windows, an event tap on macOS (asks for Accessibility permission once), and evdev/uinput on Linux (works on X11 and Wayland; the mouse is only taken over while a button is actually remapped).
- The DPI badge next to the cursor is back, as a small window.
- Built-in updates on all three systems: Windows runs the new installer silently, macOS swaps in the new app, Linux updates the AppImage itself or installs the .deb/.rpm through the system password prompt. Every download is checked against GitHub's SHA-256.
- Linux: a *Fix permissions* button installs the udev rule when you use the AppImage.

- Classic exe: opening RazerLite from the tray no longer shows a notification, and brings the existing window to the front instead of opening a second one. Quitting from the tray, or installing an update, now also closes the window.
- The window uses large screens: pages spread their sections over two or more columns when there's room, and the keyboard drawing and EQ graph grow with the window.
- Devices in the sidebar are cards again, with the battery bar and a clear Charging indicator.
- Buttons moved under the mouse, next to Performance and Power.
- The connection now says which kind of wireless: HyperSpeed, HyperPolling, Bluetooth or (older models) 2.4 GHz.
- Razer devices connected over Bluetooth are found (their Windows device path looks different from USB).
- New "Development builds" switch under Settings → Updates (with a warning first): get builds from the dev branch before they're released. Turning it off offers the latest stable release again.

## 2.1.0

- Multiple devices: mice, keyboards, mouse mats and other Razer accessories, 284 models in total, using the device list and protocol details from OpenRazer.
- New Lighting page: static, spectrum, wave, wheel, breathing (one colour, two colours or random), reactive, starlight and blinking, plus brightness per zone. Lighting is re-applied when a device reconnects.
- Built-in updates: RazerLite checks GitHub Releases and installs a new version with one click (the download is verified against GitHub's SHA-256).
- Polling rate and DPI now use the exact command each device expects (for example the DeathAdder V3 Pro reads DPI without the storage flag and uses the classic polling command over HyperSpeed).
- Kraken headsets are listed but not supported yet; they use a different protocol.

## 2.0.2

- The Active badge follows the DPI button on the mouse.
- "Set active" switches the DPI stage immediately.

## 2.0.1

- Fixed a crash at startup on Windows (the exe was built against Mono's API instead of .NET Framework's).
- Startup log and error messages instead of silently quitting.

## 2.0.0

- New interface built with Astryx, in English.
