using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Windows.Forms;

namespace RazerLite
{
    internal enum MouseBtn { Middle, Back, Forward }

    internal enum ActionKind
    {
        Default, Disabled, KeyCombo,
        BrowserBack, BrowserForward,
        PlayPause, NextTrack, PrevTrack, VolumeUp, VolumeDown, Mute,
        DpiCycle, DpiUp, DpiDown, Sniper,
        LeftClick, RightClick, MiddleClick, DoubleClick
    }

    /// <summary>Low-level mouse hook: catches the wheel click and side buttons so they can do something else.</summary>
    internal class MouseHook : IDisposable
    {
        delegate IntPtr HookProc(int nCode, IntPtr wParam, IntPtr lParam);

        [StructLayout(LayoutKind.Sequential)]
        struct MSLLHOOKSTRUCT { public int x, y; public uint mouseData, flags, time; public IntPtr extra; }

        [DllImport("user32.dll", SetLastError = true)]
        static extern IntPtr SetWindowsHookEx(int id, HookProc proc, IntPtr hMod, uint thread);
        [DllImport("user32.dll")]
        static extern bool UnhookWindowsHookEx(IntPtr h);
        [DllImport("user32.dll")]
        static extern IntPtr CallNextHookEx(IntPtr h, int n, IntPtr w, IntPtr l);
        [DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
        static extern IntPtr GetModuleHandleW(string name);

        readonly HookProc _proc;
        IntPtr _hook;

        /// <summary>Returns true when the event should be swallowed.</summary>
        public Func<MouseBtn, bool, bool> Handler;

        public MouseHook()
        {
            _proc = Callback;
            using (var p = Process.GetCurrentProcess())
            using (var m = p.MainModule)
                _hook = SetWindowsHookEx(14 /*WH_MOUSE_LL*/, _proc, GetModuleHandleW(m.ModuleName), 0);
        }

        public bool Active { get { return _hook != IntPtr.Zero; } }

        IntPtr Callback(int nCode, IntPtr wParam, IntPtr lParam)
        {
            if (nCode >= 0 && Handler != null)
            {
                var s = (MSLLHOOKSTRUCT)Marshal.PtrToStructure(lParam, typeof(MSLLHOOKSTRUCT));
                bool injected = (s.flags & 0x01) != 0;
                if (!injected)
                {
                    int msg = wParam.ToInt32();
                    MouseBtn btn = MouseBtn.Middle; bool down = false, hit = true;
                    switch (msg)
                    {
                        case 0x0207: btn = MouseBtn.Middle; down = true; break;
                        case 0x0208: btn = MouseBtn.Middle; down = false; break;
                        case 0x020B:
                        case 0x020C:
                            down = msg == 0x020B;
                            int x = (int)(s.mouseData >> 16);
                            if (x == 1) btn = MouseBtn.Back; else if (x == 2) btn = MouseBtn.Forward; else hit = false;
                            break;
                        default: hit = false; break;
                    }
                    if (hit && Handler(btn, down)) return new IntPtr(1);
                }
            }
            return CallNextHookEx(_hook, nCode, wParam, lParam);
        }

        public void Dispose()
        {
            if (_hook != IntPtr.Zero) { UnhookWindowsHookEx(_hook); _hook = IntPtr.Zero; }
        }
    }

    /// <summary>Sends keys and clicks to Windows through SendInput.</summary>
    internal static class InputSender
    {
        [StructLayout(LayoutKind.Sequential)]
        struct INPUT { public uint type; public InputUnion U; }
        [StructLayout(LayoutKind.Explicit)]
        struct InputUnion { [FieldOffset(0)] public MOUSEINPUT mi; [FieldOffset(0)] public KEYBDINPUT ki; }
        [StructLayout(LayoutKind.Sequential)]
        struct MOUSEINPUT { public int dx, dy; public uint mouseData, dwFlags, time; public IntPtr extra; }
        [StructLayout(LayoutKind.Sequential)]
        struct KEYBDINPUT { public ushort wVk, wScan; public uint dwFlags, time; public IntPtr extra; }

        [DllImport("user32.dll", SetLastError = true)]
        static extern uint SendInput(uint n, INPUT[] inputs, int size);
        [DllImport("user32.dll")]
        static extern uint MapVirtualKey(uint code, uint mapType);

        static readonly HashSet<Keys> Extended = new HashSet<Keys>
        {
            Keys.Insert, Keys.Delete, Keys.Home, Keys.End, Keys.PageUp, Keys.PageDown,
            Keys.Left, Keys.Right, Keys.Up, Keys.Down, Keys.RControlKey, Keys.RMenu,
            Keys.Divide, Keys.NumLock, Keys.PrintScreen, Keys.LWin, Keys.RWin, Keys.Apps
        };

        static INPUT Key(Keys k, bool up)
        {
            var i = new INPUT { type = 1 };
            i.U.ki.wVk = (ushort)k;
            i.U.ki.wScan = (ushort)MapVirtualKey((uint)k, 0);
            i.U.ki.dwFlags = (up ? 0x2u : 0u) | (Extended.Contains(k) ? 0x1u : 0u);
            return i;
        }

        static void Send(List<INPUT> list)
        {
            if (list.Count > 0) SendInput((uint)list.Count, list.ToArray(), Marshal.SizeOf(typeof(INPUT)));
        }

        public static void KeyTap(Keys k)
        {
            Send(new List<INPUT> { Key(k, false), Key(k, true) });
        }

        public static void Combo(KeyCombo c, bool down)
        {
            if (c == null || c.Key == Keys.None) return;
            var mods = new List<Keys>();
            if (c.Ctrl) mods.Add(Keys.LControlKey);
            if (c.Alt) mods.Add(Keys.LMenu);
            if (c.Shift) mods.Add(Keys.LShiftKey);
            if (c.Win) mods.Add(Keys.LWin);
            var list = new List<INPUT>();
            if (down) { foreach (var m in mods) list.Add(Key(m, false)); list.Add(Key(c.Key, false)); }
            else { list.Add(Key(c.Key, true)); mods.Reverse(); foreach (var m in mods) list.Add(Key(m, true)); }
            Send(list);
        }

        public static void Mouse(uint flags)
        {
            var i = new INPUT { type = 0 };
            i.U.mi.dwFlags = flags;
            Send(new List<INPUT> { i });
        }

        public const uint LEFTDOWN = 0x02, LEFTUP = 0x04, RIGHTDOWN = 0x08, RIGHTUP = 0x10, MIDDLEDOWN = 0x20, MIDDLEUP = 0x40;
    }

    internal class KeyCombo
    {
        public bool Ctrl, Alt, Shift, Win;
        public Keys Key = Keys.None;

        public override string ToString()
        {
            if (Key == Keys.None) return "";
            var parts = new List<string>();
            if (Ctrl) parts.Add("Ctrl");
            if (Alt) parts.Add("Alt");
            if (Shift) parts.Add("Shift");
            if (Win) parts.Add("Win");
            parts.Add(Key.ToString());
            return string.Join("+", parts.ToArray());
        }

        public static KeyCombo Parse(string s)
        {
            var c = new KeyCombo();
            if (string.IsNullOrEmpty(s)) return c;
            foreach (var raw in s.Split(new[] { '+' }))
            {
                var p = raw.Trim();
                if (p.Equals("Ctrl", StringComparison.OrdinalIgnoreCase)) c.Ctrl = true;
                else if (p.Equals("Alt", StringComparison.OrdinalIgnoreCase)) c.Alt = true;
                else if (p.Equals("Shift", StringComparison.OrdinalIgnoreCase)) c.Shift = true;
                else if (p.Equals("Win", StringComparison.OrdinalIgnoreCase)) c.Win = true;
                else
                {
                    try { c.Key = (Keys)Enum.Parse(typeof(Keys), p, true); } catch { c.Key = Keys.None; }
                }
            }
            return c;
        }
    }

    /// <summary>Simple key=value settings in %APPDATA%\RazerLite\settings.ini</summary>
    internal class Settings
    {
        readonly Dictionary<string, string> _v = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        public static string Dir { get { return Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "RazerLite"); } }
        static string FilePath { get { return Path.Combine(Dir, "settings.ini"); } }

        public static Settings Load()
        {
            var s = new Settings();
            try
            {
                if (File.Exists(FilePath))
                    foreach (var line in File.ReadAllLines(FilePath))
                    {
                        int i = line.IndexOf('=');
                        if (i > 0 && !line.StartsWith("#")) s._v[line.Substring(0, i).Trim()] = line.Substring(i + 1).Trim();
                    }
            }
            catch { }
            return s;
        }

        public void Save()
        {
            try
            {
                Directory.CreateDirectory(Dir);
                var lines = new List<string> { "# RazerLite settings" };
                foreach (var kv in _v) lines.Add(kv.Key + "=" + kv.Value);
                File.WriteAllLines(FilePath, lines.ToArray());
            }
            catch { }
        }

        public string Get(string k, string def) { string v; return _v.TryGetValue(k, out v) ? v : def; }
        public int GetInt(string k, int def) { int r; return int.TryParse(Get(k, ""), out r) ? r : def; }
        public bool GetBool(string k, bool def) { var v = Get(k, ""); return v == "" ? def : v == "1"; }
        public void Set(string k, object v)
        {
            if (v is bool) _v[k] = (bool)v ? "1" : "0";
            else _v[k] = Convert.ToString(v, System.Globalization.CultureInfo.InvariantCulture);
        }
    }
}
