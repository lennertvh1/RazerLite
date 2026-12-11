# RazerLite

A small, fast replacement for Razer Synapse on Windows. One portable `.exe`, no installer, no account, no background services besides itself.

- **Performance:** DPI, up to five DPI stages, polling rate (up to 8,000 Hz where the device supports it)
- **Lighting:** static, spectrum, wave, wheel, breathing, reactive, starlight and blinking, with brightness per zone
- **Buttons:** remap the thumb buttons and wheel click to key combinations, media keys, DPI stage switching, sniper mode or clicks
- **Power:** battery level, charging state and sleep timer for wireless devices
- **Updates:** checks GitHub Releases and updates itself with one click

It supports 284 Razer mice, keyboards (including Blade laptops), mouse mats and accessories, using the device list and protocol details of the [OpenRazer](https://github.com/openrazer/openrazer) project. Kraken headsets are recognised but not supported yet.

## Install

1. Download `RazerLite.exe` from the [latest release](https://github.com/lennertvh1/RazerLite/releases/latest).
2. Put it in a folder you own (for example `C:\Tools\RazerLite`) so it can update itself.
3. Uninstall or quit Razer Synapse, then run `RazerLite.exe`.

Windows SmartScreen may warn because the exe isn't signed: choose *More info → Run anyway*.

RazerLite lives in the tray. Closing the window keeps it running (remapped buttons need that); click the tray icon to open it again.

## How it works

- `src/` is the C# engine (.NET Framework 4.x, which every Windows 10/11 has). It talks to devices with 90-byte HID feature reports, the same protocol the OpenRazer Linux driver uses.
- `src/devices.json` describes, for every supported USB product ID, which features the device has and exactly which protocol steps each feature takes. It is generated from the OpenRazer drivers by `tools/gen_devices.py`, which simulates the driver's `switch (usb_pid)` logic per device.
- `src/Chroma.g.cs` is the protocol builders from OpenRazer's `razerchromacommon.c`, translated to C# by `tools/transpile_chroma.py`.
- `web/` is the interface, built with React and [Astryx](https://github.com/facebook/astryx) in a Razer-green theme. It is bundled into a single HTML file inside the exe and shown in an Edge app window, served from `127.0.0.1` only and protected by a random per-session token.
- Button remapping uses a low-level mouse hook on its own thread, so device I/O can never delay the cursor.

Settings and a log file live in `%APPDATA%\RazerLite`. `RazerLite.exe --demo` shows the interface with simulated devices.

## Building

On Windows, with Node.js installed: run `build.bat`. It uses the C# compiler that ships with Windows; the result is `build\RazerLite.exe`.

On Linux with Mono: `./build.sh` (compiles against the .NET Framework 4.5 reference assemblies so the exe runs on Windows).

`RazerLite.exe --selftest` builds every protocol step of every known device and exits non-zero if any fails. CI runs it on every push.

### Updating the device list

```sh
git clone --depth 1 https://github.com/openrazer/openrazer
python3 tools/gen_devices.py openrazer src/devices.json
python3 tools/transpile_chroma.py openrazer/driver/razerchromacommon.c src/Chroma.g.cs \
  openrazer/driver/razerchromacommon.h openrazer/driver/razercommon.h \
  openrazer/driver/razermouse_driver.h openrazer/driver/razerkbd_driver.h openrazer/driver/razeraccessory_driver.h
```

### Branches and releases

- `main` is the stable line. Releases are published from it.
- `dev` is where new work lands first. Every push to `dev` is built, self-tested and published as a prerelease named `vX.Y.Z-dev.N` (N is the CI run number). In the app, *Settings → Updates → Development builds* switches to these.

### Releasing

Bump `AssemblyVersion` in `src/Program.cs`, add a section to `CHANGELOG.md`, then push a tag such as `v2.1.1`, or run the *Build* workflow manually with *release* set to the version. The GitHub Actions workflow builds the exe on Windows, runs the self-test and publishes the release; running copies of RazerLite offer the update.

## License

GPL-3.0-or-later. Contains code and data derived from OpenRazer (GPL-2.0-or-later); see [THIRD_PARTY.md](THIRD_PARTY.md). Not affiliated with Razer Inc.
