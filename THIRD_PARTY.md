# Third-party code and data

- **OpenRazer** (GPL-2.0-or-later), https://github.com/openrazer/openrazer
  - `src-tauri/csrc/openrazer/` holds OpenRazer's `razerchromacommon.c`, `razerchromacommon.h`, `razercommon.h` and `compat.h`, unchanged, compiled into the cross-platform app.
  - `src/Chroma.g.cs` is translated from `driver/razerchromacommon.c` by `tools/transpile_chroma.py`.
  - `src/devices.json` is generated from the OpenRazer drivers and daemon by `tools/gen_devices.py`.
- **Astryx** (MIT), https://github.com/facebook/astryx — UI components and the neutral theme the RazerLite theme extends.
- **Tauri** (MIT/Apache-2.0), **hidapi** (BSD/GPL, used under the BSD licence) and other Rust crates listed in `src-tauri/Cargo.lock`.
- **React** (MIT), **Lucide** icons (ISC), **Vite** (MIT), **vite-plugin-singlefile** (MIT).

RazerLite as a whole is distributed under the GPL-3.0-or-later.
Razer, DeathAdder, BlackWidow and other product names are trademarks of Razer Inc. RazerLite is not affiliated with Razer.
