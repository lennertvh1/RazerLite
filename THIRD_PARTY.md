# Third-party code and data

- **OpenRazer** (GPL-2.0-or-later), https://github.com/openrazer/openrazer
  - `src-tauri/csrc/openrazer/` holds OpenRazer's `razerchromacommon.c`, `razerchromacommon.h`, `razercommon.h` and `compat.h`, unchanged, compiled into the cross-platform app.
  - `src/Chroma.g.cs` is translated from `driver/razerchromacommon.c` by `tools/transpile_chroma.py`.
  - `src/devices.json` is generated from the OpenRazer drivers and daemon by `tools/gen_devices.py`.
- **VIA keyboard definitions** (GPL-3.0), https://github.com/the-via/keyboards — `src-tauri/src/via_devices.json` is generated from the Keychron definitions in `v3/keychron` by `tools/gen_via.py`, together with the VIA definitions Keychron publishes in its QMK fork (https://github.com/Keychron/qmk_firmware, GPL-2.0-or-later) for models that aren't in the VIA list yet (K Pro, Max, HE and others).
- **QMK** (GPL-2.0-or-later), https://github.com/qmk/qmk_firmware: `web/src/qmk_keycodes.json` is generated from `quantum/keycodes.h` by `tools/gen_keycodes.py`; the Keychron settings commands follow `keyboards/keychron/common/keychron_raw_hid.h` in Keychron's fork.
- **VB-Audio VB-CABLE / VB-CABLE A+B** (donationware, © VB-Audio Software): not included. On request RazerLite downloads VB-CABLE from vb-audio.com and runs its installer; VB-CABLE A+B is obtained by the user from vb-audio.com.
- **wasapi** (MIT), https://github.com/HEnquist/wasapi-rs, and **windows-rs** (MIT/Apache-2.0) for Windows audio.
- **Fractal Design Scape**: the headset's HID commands were learned from how Fractal's Adjust Pro web app talks to it, for interoperability. No Fractal code is included.
- **Astryx** (MIT), https://github.com/facebook/astryx — UI components and the neutral theme the RazerLite theme extends.
- **Tauri** (MIT/Apache-2.0), **hidapi** (BSD/GPL, used under the BSD licence) and other Rust crates listed in `src-tauri/Cargo.lock`.
- **React** (MIT), **Lucide** icons (ISC), **Vite** (MIT), **vite-plugin-singlefile** (MIT).

RazerLite as a whole is distributed under the GPL-3.0-or-later.
Razer, DeathAdder, BlackWidow and other product names are trademarks of Razer Inc.; Keychron is a trademark of Keychron; Fractal Design and Scape are trademarks of Fractal Design. RazerLite is not affiliated with any of them.
