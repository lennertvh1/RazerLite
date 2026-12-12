#!/bin/sh
# Local build (Linux + Mono). Compiles against the .NET Framework 4.5 reference API so the exe runs on Windows.
set -e
cd "$(dirname "$0")"
(cd web && npx vite build >/dev/null 2>&1)
mkdir -p build && cp web/dist/index.html build/index.html
API=/usr/lib/mono/4.5-api
mcs -langversion:5 -nostdlib -lib:$API -r:$API/mscorlib.dll -r:System.dll -r:System.Core.dll -r:System.Windows.Forms.dll \
  -r:System.Drawing.dll -r:System.Web.Extensions.dll -target:winexe -optimize+ -win32icon:app.ico -nowarn:649 \
  -out:build/RazerLite.exe -resource:build/index.html,RazerLite.index.html -resource:src/devices.json,RazerLite.devices.json -resource:src-tauri/src/via_devices.json,RazerLite.via_devices.json src/*.cs
