@echo off
rem Builds RazerLite.exe on Windows with the C# compiler that ships with .NET Framework 4.x.
rem Needs Node.js for the UI bundle (web\). Output: build\RazerLite.exe
cd /d "%~dp0"
if not exist build mkdir build
pushd web
call npm ci || goto :fail
call npx vite build || goto :fail
popd
copy /y web\dist\index.html build\index.html >nul
set CSC=%WINDIR%\Microsoft.NET\Framework64\v4.0.30319\csc.exe
if not exist "%CSC%" set CSC=%WINDIR%\Microsoft.NET\Framework\v4.0.30319\csc.exe
"%CSC%" /nologo /target:winexe /optimize+ /nowarn:649 /win32icon:app.ico /out:build\RazerLite.exe ^
  /r:System.Windows.Forms.dll /r:System.Drawing.dll /r:System.Web.Extensions.dll /r:System.Core.dll ^
  /resource:build\index.html,RazerLite.index.html /resource:src\devices.json,RazerLite.devices.json /resource:src-tauri\src\via_devices.json,RazerLite.via_devices.json src\*.cs || goto :fail
echo Done: build\RazerLite.exe
exit /b 0
:fail
echo Build failed.
exit /b 1
