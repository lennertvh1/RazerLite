using System;
using System.Collections;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Threading;
using System.Web.Script.Serialization;
using Microsoft.Win32.SafeHandles;

// Non-Razer devices: Keychron keyboards (QMK/VIA raw HID) and the Fractal Design Scape headset.
// Same protocol code as the cross-platform app (src-tauri/src/via.rs and fractal.rs).
namespace RazerLite
{
    /// <summary>Input/output reports on a HID collection (Razer uses feature reports instead).</summary>
    internal interface IReportPipe : IDisposable
    {
        bool Write(byte[] report);
        /// <summary>One input report, or null on timeout.</summary>
        byte[] Read(int timeoutMs);
    }

    internal class HidPipe : IReportPipe
    {
        [DllImport("kernel32.dll", SetLastError = true)]
        static extern bool WriteFile(SafeFileHandle h, byte[] buf, int len, IntPtr written, ref NativeOverlapped ov);
        [DllImport("kernel32.dll", SetLastError = true)]
        static extern bool ReadFile(SafeFileHandle h, byte[] buf, int len, IntPtr read, ref NativeOverlapped ov);
        [DllImport("kernel32.dll", SetLastError = true)]
        static extern bool GetOverlappedResult(SafeFileHandle h, ref NativeOverlapped ov, out int bytes, bool wait);
        [DllImport("kernel32.dll")]
        static extern bool CancelIoEx(SafeFileHandle h, ref NativeOverlapped ov);
        [DllImport("kernel32.dll", SetLastError = true)]
        static extern IntPtr CreateEventW(IntPtr sec, bool manual, bool initial, IntPtr name);
        [DllImport("kernel32.dll")]
        static extern uint WaitForSingleObject(IntPtr h, uint ms);
        [DllImport("kernel32.dll")]
        static extern bool CloseHandle(IntPtr h);
        [DllImport("kernel32.dll")]
        static extern bool ResetEvent(IntPtr h);

        const int ERROR_IO_PENDING = 997;
        readonly SafeFileHandle _h;
        readonly int _inLen, _outLen;
        readonly IntPtr _ev;
        // A read that timed out stays pending; its buffer must outlive it, so reads reuse one pinned buffer.
        readonly byte[] _rbuf;
        GCHandle _pin;
        bool _readPending;
        NativeOverlapped _rov;

        public HidPipe(HidInfo info)
        {
            _h = NativeHid.CreateFileW(info.Path, 0xC0000000 /*read|write*/, 3, IntPtr.Zero, 3, 0x40000000 /*overlapped*/, IntPtr.Zero);
            if (_h.IsInvalid) throw new IOException("can't open " + info.Path + " (error " + Marshal.GetLastWin32Error() + ")");
            _inLen = Math.Max(1, info.InputLength);
            _outLen = Math.Max(1, info.OutputLength);
            _ev = CreateEventW(IntPtr.Zero, true, false, IntPtr.Zero);
            _rbuf = new byte[_inLen];
            _pin = GCHandle.Alloc(_rbuf, GCHandleType.Pinned);
        }

        public bool Write(byte[] report)
        {
            // Windows wants exactly OutputReportByteLength bytes, report id first.
            var buf = new byte[_outLen];
            Array.Copy(report, buf, Math.Min(report.Length, _outLen));
            var ev = CreateEventW(IntPtr.Zero, true, false, IntPtr.Zero);
            try
            {
                var ov = new NativeOverlapped { EventHandle = ev };
                if (!WriteFile(_h, buf, buf.Length, IntPtr.Zero, ref ov) && Marshal.GetLastWin32Error() != ERROR_IO_PENDING) return false;
                if (WaitForSingleObject(ev, 1000) != 0) { CancelIoEx(_h, ref ov); return false; }
                int n;
                return GetOverlappedResult(_h, ref ov, out n, false);
            }
            finally { CloseHandle(ev); }
        }

        public byte[] Read(int timeoutMs)
        {
            if (!_readPending)
            {
                ResetEvent(_ev);
                _rov = new NativeOverlapped { EventHandle = _ev };
                if (!ReadFile(_h, _rbuf, _inLen, IntPtr.Zero, ref _rov) && Marshal.GetLastWin32Error() != ERROR_IO_PENDING) return null;
                _readPending = true;
            }
            if (WaitForSingleObject(_ev, (uint)Math.Max(0, timeoutMs)) != 0) return null; // keep the read pending for next time
            _readPending = false;
            int n;
            if (!GetOverlappedResult(_h, ref _rov, out n, false) || n <= 0) return null;
            var r = new byte[n];
            Array.Copy(_rbuf, r, n);
            return r;
        }

        public void Dispose()
        {
            if (_readPending) { CancelIoEx(_h, ref _rov); WaitForSingleObject(_ev, 200); }
            _h.Dispose();
            CloseHandle(_ev);
            if (_pin.IsAllocated) _pin.Free();
        }

        /// <summary>Sends a report and waits for an input report that <paramref name="accept"/> likes, skipping others.</summary>
        public static byte[] Request(IReportPipe p, byte[] report, int timeoutMs, Func<byte[], bool> accept)
        {
            while (p.Read(0) != null) { } // drain stale reports
            if (!p.Write(report)) return null;
            var end = DateTime.UtcNow.AddMilliseconds(timeoutMs);
            while (DateTime.UtcNow < end)
            {
                var r = p.Read(Math.Max(1, (int)(end - DateTime.UtcNow).TotalMilliseconds));
                if (r != null && accept(r)) return r;
            }
            return null;
        }
    }

    internal interface IOtherDevice : IDisposable
    {
        string Key { get; }
        string Name { get; }
        string Brand { get; }
        string Type { get; }
        string Connection { get; }
        int Vid { get; }
        int Pid { get; }
        bool Responsive { get; }
        bool Broken { get; }
        int Battery { get; }
        string Firmware { get; }
        void Refresh();
        void Fill(Dictionary<string, object> json);
        ApiResult Handle(string path, Dictionary<string, object> body);
    }

    // ================================================================ Keychron / VIA

    internal class ViaControl
    {
        public string Name, Label, Group, Type, ShowIf;
        public int Channel, Id;
        public object Options;

        public int Width
        {
            get
            {
                if (Type == "color" || Type == "keycode") return 2;
                if (Type == "range")
                {
                    var o = Options as ArrayList;
                    if (o != null && o.Count > 1 && Convert.ToInt32(o[1]) > 255) return 2;
                }
                return 1;
            }
        }
    }

    internal class ViaDef
    {
        public int Vid, Pid, Rows, Cols, Layout = -1, Custom = -1;
        public string Name;
        public List<ViaControl> Controls = new List<ViaControl>();

        static Dictionary<long, ViaDef> _all;
        public static ArrayList Layouts = new ArrayList(), Customs = new ArrayList();
        public static Dictionary<long, ViaDef> All
        {
            get
            {
                if (_all != null) return _all;
                var d = new Dictionary<long, ViaDef>();
                string json;
                using (var s = Assembly.GetExecutingAssembly().GetManifestResourceStream("RazerLite.via_devices.json"))
                using (var r = new StreamReader(s)) json = r.ReadToEnd();
                var root = new JavaScriptSerializer { MaxJsonLength = int.MaxValue }.Deserialize<Dictionary<string, object>>(json);
                foreach (Dictionary<string, object> e in (ArrayList)root["devices"])
                {
                    var def = new ViaDef { Vid = Convert.ToInt32(e["vid"]), Pid = Convert.ToInt32(e["pid"]), Name = (string)e["name"] };
                    object v;
                    if (e.TryGetValue("rows", out v) && v != null) def.Rows = Convert.ToInt32(v);
                    if (e.TryGetValue("cols", out v) && v != null) def.Cols = Convert.ToInt32(v);
                    if (e.TryGetValue("layout", out v) && v != null) def.Layout = Convert.ToInt32(v);
                    if (e.TryGetValue("custom", out v) && v != null) def.Custom = Convert.ToInt32(v);
                    object cs;
                    if (e.TryGetValue("controls", out cs) && cs != null)
                        foreach (Dictionary<string, object> c in (ArrayList)cs)
                            def.Controls.Add(new ViaControl
                            {
                                Name = (string)c["name"], Label = c["label"] as string, Group = c.ContainsKey("group") ? c["group"] as string ?? "" : "",
                                Type = (string)c["type"], Channel = Convert.ToInt32(c["channel"]), Id = Convert.ToInt32(c["id"]),
                                Options = c.ContainsKey("options") ? c["options"] : null, ShowIf = c.ContainsKey("showIf") ? c["showIf"] as string : null,
                            });
                    d[((long)def.Vid << 16) | (uint)def.Pid] = def;
                }
                object lay, cus;
                if (root.TryGetValue("layouts", out lay) && lay is ArrayList) Layouts = (ArrayList)lay;
                if (root.TryGetValue("customKeycodes", out cus) && cus is ArrayList) Customs = (ArrayList)cus;
                return _all = d;
            }
        }

        public static ViaDef Find(int vid, int pid)
        {
            ViaDef d;
            return All.TryGetValue(((long)vid << 16) | (uint)pid, out d) ? d : null;
        }
    }

    internal class ViaKeyboard : IOtherDevice
    {
        public const int VID = 0x3434;
        public const int UsagePage = 0xFF60, UsageId = 0x61;
        const int Report = 32;
        const byte GetProtocol = 0x01, GetKeyboardValue = 0x02, FirmwareVersion = 0x04,
                   CustomSet = 0x07, CustomGet = 0x08, CustomSave = 0x09, Unhandled = 0xFF,
                   SetKeycode = 0x05, MacroCount = 0x0C, MacroSize = 0x0D, MacroGet = 0x0E, MacroSet = 0x0F,
                   LayerCount = 0x11, KeymapGet = 0x12, EncoderGet = 0x14, EncoderSet = 0x15;
        const int Chunk = 28;
        // Keychron's own commands (keyboards/keychron/common/keychron_raw_hid.h), only in newer firmware.
        const byte KcProtocol = 0xA0, KcMisc = 0xA7, MiscProtocol = 0x01, DebounceGet = 0x05, DebounceSet = 0x06,
                   LpmGet = 0x0B, LpmSet = 0x0C, RateGet = 0x0D, RateSet = 0x0E, NkroGet = 0x12, NkroSet = 0x13;
        const byte MiscDebounce = 1 << 2, MiscLpm = 1 << 4, MiscRate = 1 << 5, MiscNkro = 1 << 7;

        bool _loaded;
        public int Layers;
        public ushort[] Keymap = new ushort[0];
        public ushort[][][] Encoders = new ushort[0][][];
        public int MacroBytes;
        public List<byte[]> Macros = new List<byte[]>();
        public int[] Debounce, Rate, Lpm; // null when the firmware doesn't have it
        public bool? Nkro;

        readonly IReportPipe _p;
        readonly ViaDef _def;
        readonly string _key;
        readonly Dictionary<string, byte[]> _values = new Dictionary<string, byte[]>();
        int _failures, _protocol;
        string _fw;
        bool _ok;

        public ViaKeyboard(IReportPipe p, ViaDef def, string key) { _p = p; _def = def; _key = key; }

        public string Key { get { return _key; } }
        public string Name { get { return _def.Name; } }
        public string Brand { get { return "Keychron"; } }
        public string Type { get { return "keyboard"; } }
        public string Connection { get { return "Wired"; } }
        public int Vid { get { return _def.Vid; } }
        public int Pid { get { return _def.Pid; } }
        public bool Responsive { get { return _ok; } }
        public bool Broken { get { return _failures >= 3; } }
        public int Battery { get { return -1; } }
        public string Firmware { get { return _fw; } }

        byte[] Cmd(params byte[] data)
        {
            var out_ = new byte[Report + 1]; // report id 0, then 32 bytes
            Array.Copy(data, 0, out_, 1, Math.Min(data.Length, Report));
            byte first = data[0];
            var r = HidPipe.Request(_p, out_, 600, x => x.Length > 1 && (x[1] == first || x[1] == Unhandled));
            if (r == null) { _failures++; return null; }
            _failures = 0;
            if (r[1] == Unhandled) return null;
            var payload = new byte[r.Length - 1];
            Array.Copy(r, 1, payload, 0, payload.Length);
            return payload;
        }

        public void Refresh()
        {
            var v = Cmd(GetProtocol);
            _ok = v != null;
            if (v == null) return;
            _protocol = (v[1] << 8) | v[2];
            if (_fw == null)
            {
                var f = Cmd(GetKeyboardValue, FirmwareVersion);
                if (f != null)
                {
                    uint n = ((uint)f[2] << 24) | ((uint)f[3] << 16) | ((uint)f[4] << 8) | f[5];
                    if (n != 0) _fw = "0x" + n.ToString("x8");
                }
            }
            foreach (var c in _def.Controls)
            {
                var r = Cmd(CustomGet, (byte)c.Channel, (byte)c.Id);
                if (r != null) { var b = new byte[c.Width]; Array.Copy(r, 3, b, 0, b.Length); _values[c.Name] = b; }
            }
            if (!_loaded) LoadAll();
        }

        int EncoderCount()
        {
            if (_def.Layout < 0 || _def.Layout >= ViaDef.Layouts.Count) return 0;
            int n = 0;
            foreach (ArrayList k in (ArrayList)ViaDef.Layouts[_def.Layout])
                if (k.Count > 6) n = Math.Max(n, Convert.ToInt32(k[6]) + 1);
            return n;
        }

        /// <summary>Reads the keymap of every layer, the knobs, the macros and Keychron's own settings.</summary>
        public void LoadAll()
        {
            _loaded = true;
            int rows = _def.Rows, cols = _def.Cols;
            var lc = Cmd(LayerCount);
            Layers = lc != null ? lc[1] : 0;
            Keymap = new ushort[0];
            if (rows > 0 && cols > 0 && Layers > 0)
            {
                int total = Layers * rows * cols * 2;
                var buf = new List<byte>(total);
                for (int off = 0; off < total; off += Chunk)
                {
                    int n = Math.Min(Chunk, total - off);
                    var r = Cmd(KeymapGet, (byte)(off >> 8), (byte)off, (byte)n);
                    if (r == null) break;
                    buf.AddRange(r.Skip(4).Take(n));
                }
                if (buf.Count == total)
                {
                    Keymap = new ushort[total / 2];
                    for (int i = 0; i < Keymap.Length; i++) Keymap[i] = (ushort)((buf[2 * i] << 8) | buf[2 * i + 1]);
                }
            }
            int enc = EncoderCount();
            Encoders = new ushort[Layers][][];
            for (int l = 0; l < Layers; l++)
            {
                Encoders[l] = new ushort[enc][];
                for (int e = 0; e < enc; e++)
                {
                    Encoders[l][e] = new ushort[2];
                    for (int dir = 0; dir < 2; dir++)
                    {
                        var r = Cmd(EncoderGet, (byte)l, (byte)e, (byte)dir);
                        Encoders[l][e][dir] = r == null ? (ushort)0 : (ushort)((r[4] << 8) | r[5]);
                    }
                }
            }
            ReadMacros();
            ReadKeychron();
        }

        void ReadMacros()
        {
            Macros = new List<byte[]>();
            var c = Cmd(MacroCount);
            var z = Cmd(MacroSize);
            int count = c != null ? c[1] : 0;
            MacroBytes = z != null ? (z[1] << 8) | z[2] : 0;
            if (count == 0 || MacroBytes == 0) return;
            var buf = new List<byte>(MacroBytes);
            // Stop once every macro's terminator has been seen; the rest of the buffer is unused.
            for (int off = 0; off < MacroBytes && buf.Count(b => b == 0) < count; off += Chunk)
            {
                int n = Math.Min(Chunk, MacroBytes - off);
                var r = Cmd(MacroGet, (byte)(off >> 8), (byte)off, (byte)n);
                if (r == null) return;
                buf.AddRange(r.Skip(4).Take(n));
            }
            var cur = new List<byte>();
            foreach (var b in buf)
            {
                if (Macros.Count >= count) break;
                if (b == 0) { Macros.Add(cur.ToArray()); cur.Clear(); } else cur.Add(b);
            }
            while (Macros.Count < count) Macros.Add(new byte[0]);
        }

        void ReadKeychron()
        {
            Debounce = Rate = Lpm = null;
            Nkro = null;
            if (Cmd(KcProtocol) == null) return;
            var m = Cmd(KcMisc, MiscProtocol);
            if (m == null) return;
            byte f = m[5];
            if ((f & MiscDebounce) != 0) { var r = Cmd(KcMisc, DebounceGet); if (r != null && r[2] == 0) Debounce = new int[] { r[4], r[5] }; }
            if ((f & MiscNkro) != 0) { var r = Cmd(KcMisc, NkroGet); if (r != null && r[2] == 0 && (r[3] & 6) != 0) Nkro = (r[3] & 1) == 1; }
            if ((f & MiscRate) != 0) { var r = Cmd(KcMisc, RateGet); if (r != null && r[2] == 0) Rate = new int[] { r[3], r[4] }; }
            if ((f & MiscLpm) != 0) { var r = Cmd(KcMisc, LpmGet); if (r != null && r[2] == 0) Lpm = new int[] { r[3] | (r[4] << 8), r[5] | (r[6] << 8) }; }
        }

        object KeyboardJson()
        {
            var j = new Dictionary<string, object>
            {
                { "rows", _def.Rows }, { "cols", _def.Cols }, { "layers", Layers },
                { "keymap", Keymap.Select(k => (int)k).ToArray() },
                { "encoders", Encoders.Select(l => l.Select(e => new[] { (int)e[0], (int)e[1] }).ToArray()).ToArray() },
                { "keys", _def.Layout >= 0 && _def.Layout < ViaDef.Layouts.Count ? ViaDef.Layouts[_def.Layout] : new ArrayList() },
                { "custom", _def.Custom >= 0 && _def.Custom < ViaDef.Customs.Count ? ViaDef.Customs[_def.Custom] : new ArrayList() },
                { "macros", Macros.Select(m => m.Select(b => (int)b).ToArray()).ToArray() }, { "macroSize", MacroBytes },
                { "keychron", new Dictionary<string, object>
                    {
                        { "debounce", Debounce == null ? null : new Dictionary<string, object> { { "type", Debounce[0] }, { "time", Debounce[1] } } },
                        { "nkro", Nkro },
                        { "rate", Rate == null ? null : new Dictionary<string, object> { { "div", Rate[0] }, { "mask", Rate[1] } } },
                        { "lpm", Lpm == null ? null : new Dictionary<string, object> { { "backlight", Lpm[0] }, { "idle", Lpm[1] } } },
                    } },
            };
            return j;
        }

        static int Num(Dictionary<string, object> b, string k) { object v; return b.TryGetValue(k, out v) && v != null ? Convert.ToInt32(v) : 0; }

        ApiResult SetKey(Dictionary<string, object> b)
        {
            int layer = Num(b, "layer"), row = Num(b, "row"), col = Num(b, "col"), code = Num(b, "code");
            if (layer >= Layers || row >= _def.Rows || col >= _def.Cols) return new ApiResult(false, "That key isn't on this keyboard.");
            if (Cmd(SetKeycode, (byte)layer, (byte)row, (byte)col, (byte)(code >> 8), (byte)code) == null) return new ApiResult(false, _def.Name + " didn't accept the change.");
            int i = (layer * _def.Rows + row) * _def.Cols + col;
            if (i < Keymap.Length) Keymap[i] = (ushort)code;
            return new ApiResult(true, "");
        }

        ApiResult SetEncoder(Dictionary<string, object> b)
        {
            int layer = Num(b, "layer"), id = Num(b, "id"), dir = Math.Min(1, Num(b, "dir")), code = Num(b, "code");
            if (Cmd(EncoderSet, (byte)layer, (byte)id, (byte)dir, (byte)(code >> 8), (byte)code) == null) return new ApiResult(false, _def.Name + " didn't accept the change.");
            if (layer < Encoders.Length && id < Encoders[layer].Length) Encoders[layer][id][dir] = (ushort)code;
            return new ApiResult(true, "");
        }

        ApiResult SetMacros(Dictionary<string, object> b)
        {
            object v;
            var list = b.TryGetValue("macros", out v) ? v as ArrayList : null;
            var macros = new List<byte[]>();
            if (list != null)
                foreach (var m in list)
                    macros.Add(((ArrayList)m).Cast<object>().Select(x => (byte)Convert.ToInt32(x)).Where(x => x != 0).ToArray());
            while (macros.Count < Macros.Count) macros.Add(new byte[0]);
            macros = macros.Take(Macros.Count).ToList();
            var buf = new List<byte>();
            foreach (var m in macros) { buf.AddRange(m); buf.Add(0); }
            if (buf.Count > MacroBytes) return new ApiResult(false, "The macros are too long: " + buf.Count + " of " + MacroBytes + " bytes.");
            for (int off = 0; off < buf.Count; off += Chunk)
            {
                int n = Math.Min(Chunk, buf.Count - off);
                var p = new List<byte> { MacroSet, (byte)(off >> 8), (byte)off, (byte)n };
                p.AddRange(buf.Skip(off).Take(n));
                if (Cmd(p.ToArray()) == null) return new ApiResult(false, _def.Name + " didn't accept the macros.");
            }
            Macros = macros;
            return new ApiResult(true, "Macros saved to the keyboard.");
        }

        ApiResult SetKeychron(Dictionary<string, object> b)
        {
            string setting = b.ContainsKey("setting") ? Convert.ToString(b["setting"]) : "";
            var v = b.ContainsKey("value") ? b["value"] as Dictionary<string, object> : null;
            if (v == null) v = new Dictionary<string, object>();
            byte[] r;
            string msg;
            switch (setting)
            {
                case "debounce":
                    {
                        int t = Math.Min(6, Num(v, "type")), ms = Math.Min(255, Num(v, "time"));
                        r = Cmd(KcMisc, DebounceSet, (byte)t, (byte)ms);
                        if (r != null && r[2] == 0) Debounce = new[] { t, ms };
                        msg = "Debounce set to " + ms + " ms.";
                        break;
                    }
                case "nkro":
                    {
                        bool on = v.ContainsKey("on") && Convert.ToBoolean(v["on"]);
                        r = Cmd(KcMisc, NkroSet, (byte)(on ? 1 : 0));
                        if (r != null && r[2] == 0) Nkro = on;
                        msg = "N-key rollover " + (on ? "on." : "off.");
                        break;
                    }
                case "rate":
                    {
                        int div = Math.Min(6, Num(v, "div"));
                        r = Cmd(KcMisc, RateSet, (byte)div);
                        if (r != null && r[2] == 0 && Rate != null) Rate[0] = div;
                        msg = "Report rate " + (8000 >> div) + " Hz.";
                        break;
                    }
                case "lpm":
                    {
                        int bl = Math.Max(5, Math.Min(65535, Num(v, "backlight"))), idle = Math.Max(60, Math.Min(65535, Num(v, "idle")));
                        r = Cmd(KcMisc, LpmSet, (byte)bl, (byte)(bl >> 8), (byte)idle, (byte)(idle >> 8));
                        if (r != null && r[2] == 0) Lpm = new[] { bl, idle };
                        msg = "Sleep timers saved.";
                        break;
                    }
                default: return new ApiResult(false, "Unknown setting.");
            }
            return r != null && r[2] == 0 ? new ApiResult(true, msg) : new ApiResult(false, _def.Name + " didn't accept the change.");
        }

        object Value(ViaControl c)
        {
            byte[] b;
            _values.TryGetValue(c.Name, out b);
            if (c.Type == "color") return new[] { b != null && b.Length > 0 ? (int)b[0] : 0, b != null && b.Length > 1 ? (int)b[1] : 0 };
            if (b == null || b.Length == 0) return 0;
            return c.Width == 2 && b.Length >= 2 ? (b[0] << 8) | b[1] : (int)b[0];
        }

        public void Fill(Dictionary<string, object> j)
        {
            j["via"] = new Dictionary<string, object>
            {
                { "protocol", _protocol },
                { "controls", _def.Controls.Select(c => (object)new Dictionary<string, object>
                    {
                        { "name", c.Name }, { "label", c.Label }, { "group", c.Group }, { "type", c.Type },
                        { "options", c.Options }, { "showIf", c.ShowIf }, { "value", Value(c) },
                    }).ToList() },
                { "keyboard", KeyboardJson() },
            };
        }

        public ApiResult Handle(string path, Dictionary<string, object> body)
        {
            switch (path)
            {
                case "/api/via-key": return SetKey(body);
                case "/api/via-encoder": return SetEncoder(body);
                case "/api/via-macros": return SetMacros(body);
                case "/api/via-keychron": return SetKeychron(body);
                case "/api/via-reload": LoadAll(); return new ApiResult(true, "Read the keyboard again.");
            }
            if (path != "/api/via") return new ApiResult(false, "Unknown request for this device.");
            string name = body.ContainsKey("name") ? Convert.ToString(body["name"]) : "";
            var c = _def.Controls.FirstOrDefault(x => x.Name == name);
            if (c == null) return new ApiResult(false, "Unknown setting.");
            bool save = !body.ContainsKey("save") || Convert.ToBoolean(body["save"]);
            object val;
            body.TryGetValue("value", out val);
            byte[] bytes;
            if (c.Type == "color")
            {
                var a = val as ArrayList;
                if (a == null || a.Count != 2) return new ApiResult(false, "Colour needs hue and saturation.");
                bytes = new[] { (byte)Math.Min(255, Math.Max(0, Convert.ToInt32(a[0]))), (byte)Math.Min(255, Math.Max(0, Convert.ToInt32(a[1]))) };
            }
            else
            {
                int n = Math.Max(0, Convert.ToInt32(val ?? 0));
                bytes = c.Width == 2 ? new[] { (byte)(n >> 8), (byte)n } : new[] { (byte)Math.Min(255, n) };
            }
            var msg = new List<byte> { CustomSet, (byte)c.Channel, (byte)c.Id };
            msg.AddRange(bytes);
            if (Cmd(msg.ToArray()) == null) return new ApiResult(false, _def.Name + " didn't accept the change.");
            _values[c.Name] = bytes;
            if (save) Cmd(CustomSave, (byte)c.Channel); // EEPROM write; the UI only asks for it when a slider is let go
            return new ApiResult(true, (c.Label ?? "Setting") + " updated.");
        }

        public void Dispose() { _p.Dispose(); }
    }

    // ================================================================ Fractal Design Scape

    internal class EqBand
    {
        public int Type; public double Freq, Gain, Q;
        public Dictionary<string, object> Json() { return new Dictionary<string, object> { { "type", Type }, { "freq", Freq }, { "gain", Gain }, { "q", Q } }; }
        public EqBand Clamp()
        {
            return new EqBand { Type = Math.Max(0, Math.Min(6, Type)), Freq = Math.Round(Math.Max(20, Math.Min(20000, Freq))), Gain = Math.Max(-12, Math.Min(12, Gain)), Q = Math.Max(0.1, Math.Min(10, Q)) };
        }
    }

    internal class EqPreset
    {
        public string Name;
        public List<EqBand> Bands = new List<EqBand>();
    }

    internal static class Biquad
    {
        public const int Peak = 0, LowShelf = 1, HighShelf = 2, LowPass = 3, HighPass = 4, Notch = 5, BandPass = 6;

        /// <summary>RBJ cookbook, normalised: b0, b1, b2, a1, a2. Same formulas as Adjust Pro.</summary>
        public static double[] Coefs(EqBand b, double fs)
        {
            double w0 = 2 * Math.PI * b.Freq / fs, sn = Math.Sin(w0), cs = Math.Cos(w0), alpha = sn / (2 * Math.Max(0.01, b.Q));
            double A = Math.Pow(10, b.Gain / 40), sa = Math.Sqrt(A), d;
            switch (b.Type)
            {
                case BandPass: d = 1 + alpha; return new[] { sn / 2 / d, 0, -sn / 2 / d, -2 * cs / d, (1 - alpha) / d };
                case HighPass: d = 1 + alpha; return new[] { (1 + cs) / 2 / d, -(1 + cs) / d, (1 + cs) / 2 / d, -2 * cs / d, (1 - alpha) / d };
                case LowPass: d = 1 + alpha; return new[] { (1 - cs) / 2 / d, (1 - cs) / d, (1 - cs) / 2 / d, -2 * cs / d, (1 - alpha) / d };
                case Notch: d = 1 + alpha; return new[] { 1 / d, -2 * cs / d, 1 / d, -2 * cs / d, (1 - alpha) / d };
                case LowShelf:
                    d = A + 1 + (A - 1) * cs + 2 * sa * alpha;
                    return new[] { A * (A + 1 - (A - 1) * cs + 2 * sa * alpha) / d, 2 * A * (A - 1 - (A + 1) * cs) / d, A * (A + 1 - (A - 1) * cs - 2 * sa * alpha) / d,
                                   -2 * (A - 1 + (A + 1) * cs) / d, (A + 1 + (A - 1) * cs - 2 * sa * alpha) / d };
                case HighShelf:
                    d = 1 + A - (A - 1) * cs + 2 * sa * alpha;
                    return new[] { A * (A + 1 + (A - 1) * cs + 2 * sa * alpha) / d, -2 * A * (A - 1 + (A + 1) * cs) / d, A * (A + 1 + (A - 1) * cs - 2 * sa * alpha) / d,
                                   2 * (A - 1 - (A + 1) * cs) / d, (1 + A - (A - 1) * cs - 2 * sa * alpha) / d };
                default:
                    d = 1 + alpha / A;
                    return new[] { (1 + alpha * A) / d, -2 * cs / d, (1 - alpha * A) / d, -2 * cs / d, (1 - alpha / A) / d };
            }
        }
    }

    internal class ScapeHeadset : IOtherDevice
    {
        public const int VID = 0x36BC, HeadsetPid = 0x2001, DonglePid = 0x0001;
        public const int UsagePage = 0xFF00, UsageId = 0x01;
        const byte ReportId = 2;
        const byte Headset = 241, Dongle = 17, Eq_ = 167, Effect = 164;
        const byte GetFw = 1, GetState = 33, SideTone = 52, Enc = 54, SelectEq = 7, SelectEffectSlot = 4;
        const byte StUp = 2, StDown = 3;
        const byte SetEqSettings = 1, SetEqCoef = 2, CommitEq = 3, GetEqSettings = 4, CommitLive = 1, CommitSave = 2, AllRates = 7;
        public const int MaxBands = 5;
        static readonly int[] RateIds = { 1, 2, 4 };
        static readonly double[] Rates = { 44000, 48000, 96000 };
        public List<EqPreset> Eq = new List<EqPreset>();
        const int StMaxSteps = 50;

        readonly IReportPipe _p;
        readonly string _key;
        readonly bool _dongle;
        readonly int _pid;
        int _failures;
        string _fw;
        public bool Connected, LightOn, MicMuted, BoomMic, SidetoneOn, EncOn;
        public int EqSlot, BatteryLevel = -1, SidetoneCode;

        public ScapeHeadset(IReportPipe p, string key, bool viaDongle, int pid) { _p = p; _key = key; _dongle = viaDongle; _pid = pid; }

        public string Key { get { return _key; } }
        public string Name { get { return "Fractal Design Scape"; } }
        public string Brand { get { return "Fractal Design"; } }
        public string Type { get { return "headset"; } }
        public string Connection { get { return _dongle ? "Wireless · 2.4 GHz" : "Wired"; } }
        public int Vid { get { return VID; } }
        public int Pid { get { return _pid; } }
        public bool Responsive { get { return Connected; } }
        public bool Broken { get { return _failures >= 4; } }
        public int Battery { get { return Connected ? BatteryLevel : -1; } }
        public string Firmware { get { return _fw; } }

        public static int LevelFromCode(int code) { return code < 50 ? 0 : (Math.Min(100, (code - 50) * 2) + 5) / 10 * 10; }
        public static int CodeFromLevel(int level) { int l = (Math.Min(100, Math.Max(0, level)) + 5) / 10 * 10; return l == 0 ? 0 : 50 + l / 2; }

        /// <summary>Returns the payload [type, cmd, status, data...] without the report id.</summary>
        byte[] Cmd(params byte[] payload)
        {
            var out_ = new byte[64];
            out_[0] = ReportId;
            Array.Copy(payload, 0, out_, 1, payload.Length);
            byte t = payload[0], c = payload[1];
            // Windows puts the input report id first; skip it whatever its value.
            Func<byte[], byte[]> strip = r => r.Length > 2 && r[1] == t && r[2] == c ? r.Skip(1).ToArray() : r;
            var res = HidPipe.Request(_p, out_, 1000, r => { var d = strip(r); return d.Length > 3 && d[0] == t && d[1] == c; });
            if (res == null) { _failures++; return null; }
            _failures = 0;
            return strip(res);
        }

        public void Refresh()
        {
            if (_dongle)
            {
                var d = Cmd(Dongle, GetState);
                if (d == null) { Connected = false; return; }
                Connected = d[3] == 1;
                if (!Connected) return;
            }
            var s = Cmd(Headset, GetState);
            if (s == null) { Connected = false; return; }
            Connected = true;
            Func<int, int> b = i => i < s.Length ? s[i] : 0;
            BoomMic = b(3) == 0;
            MicMuted = b(4) == 0;
            EqSlot = b(5); // 1..3, as the LEDs on the headset show it
            LightOn = b(6) != 0;
            BatteryLevel = b(14);
            SidetoneOn = b(15) == 1;
            SidetoneCode = b(16);
            EncOn = b(19) == 1;
            if (_fw == null)
            {
                var f = Cmd(Headset, GetFw);
                if (f != null)
                {
                    var chars = f.Skip(3).Take(16).TakeWhile(x => x != 0).Where(x => x >= 32 && x < 127).Select(x => (char)x).ToArray();
                    if (chars.Length > 0) _fw = new string(chars);
                }
            }
            if (Eq.Count == 0) ReadEq();
        }

        /// <summary>Reads presets 1..3. Presets 2 and 3 that were never changed live in factory slots 4 and 5.</summary>
        public void ReadEq()
        {
            var list = new List<EqPreset>();
            for (byte slot = 1; slot <= 3; slot++)
            {
                var d = Cmd(Eq_, GetEqSettings, slot, 0);
                if (d == null) return;
                string name = null;
                if (slot != 1 && (d.Length < 4 || d[3] == 0))
                {
                    d = Cmd(Eq_, GetEqSettings, (byte)(slot + 2), 0);
                    if (d == null) return;
                    name = slot == 2 ? "Clarity" : "Depth";
                }
                if (name == null)
                {
                    var m = Cmd(Eq_, GetEqSettings, slot, 1);
                    if (m != null && m.Length > 4 && m[3] > 0)
                        name = new string(m.Skip(4).Take(m[3]).Where(c => c >= 32 && c < 127).Select(c => (char)c).ToArray());
                }
                list.Add(new EqPreset { Name = string.IsNullOrEmpty(name) ? "Preset " + slot : name, Bands = ParseBands(d) });
            }
            Eq = list;
        }

        static List<EqBand> ParseBands(byte[] d)
        {
            var bands = new List<EqBand>();
            for (int l = 0; l < MaxBands; l++)
            {
                int b = 3 + 12 * l;
                if (d.Length < b + 12 || d[b] == 0) continue;
                int freq = d[b + 2] | (d[b + 3] << 8);
                if (freq > 20000) continue;
                bands.Add(new EqBand { Type = d[b + 1], Freq = freq, Gain = Math.Round(BitConverter.ToSingle(d, b + 4), 1), Q = Math.Round(BitConverter.ToSingle(d, b + 8), 2) });
            }
            return bands;
        }

        /// <summary>Sends a preset: settings, coefficients for each sample rate, then a commit (save, or live preview).</summary>
        public bool WriteEq(byte slot, string name, List<EqBand> input, bool save)
        {
            var bands = input.Take(MaxBands).Select(b => b.Clamp()).ToList();
            if (bands.Count == 0) bands.Add(new EqBand { Type = Biquad.Peak, Freq = 1000, Gain = 0, Q = 0.7 }); // flat
            var settings = new List<byte> { Eq_, SetEqSettings, (byte)((slot << 4) | AllRates) };
            for (int i = 0; i < MaxBands; i++)
            {
                if (i < bands.Count)
                {
                    var b = bands[i];
                    int f = (int)b.Freq;
                    settings.AddRange(new byte[] { 1, (byte)b.Type, (byte)f, (byte)(f >> 8) });
                    settings.AddRange(BitConverter.GetBytes((float)b.Gain));
                    settings.AddRange(BitConverter.GetBytes((float)b.Q));
                }
                else
                {
                    settings.AddRange(new byte[] { 0, Biquad.Peak, 32, 0 });
                    settings.AddRange(BitConverter.GetBytes(0f));
                    settings.AddRange(BitConverter.GetBytes(0.5f));
                }
            }
            if (Cmd(settings.ToArray()) == null) return false;
            for (int i = 0; i < bands.Count; i++)
                for (int r = 0; r < Rates.Length; r++)
                {
                    var p = new List<byte> { Eq_, SetEqCoef, slot, (byte)RateIds[r], (byte)i };
                    foreach (var v in Biquad.Coefs(bands[i], Rates[r])) p.AddRange(BitConverter.GetBytes((float)v));
                    if (Cmd(p.ToArray()) == null) return false;
                }
            name = new string((name ?? "Custom").Where(c => c >= 32 && c < 127).Take(24).ToArray());
            var commit = new List<byte> { Eq_, CommitEq, slot, save ? CommitSave : CommitLive };
            commit.AddRange(BitConverter.GetBytes(0f));
            commit.Add((byte)name.Length);
            commit.AddRange(name.Select(c => (byte)c));
            if (Cmd(commit.ToArray()) == null) return false;
            if (save && slot >= 1 && slot <= Eq.Count) Eq[slot - 1] = new EqPreset { Name = name, Bands = bands };
            return true;
        }

        public void Fill(Dictionary<string, object> j)
        {
            j["headset"] = new Dictionary<string, object>
            {
                { "connected", Connected }, { "eqSlot", EqSlot }, { "lightOn", LightOn }, { "micMuted", MicMuted }, { "boomMic", BoomMic },
                { "sidetone", SidetoneOn || SidetoneCode > 0 ? LevelFromCode(SidetoneCode) : 0 },
                { "noiseCancelling", EncOn }, { "viaDongle", _dongle },
                { "eq", Eq.Select(p => (object)new Dictionary<string, object> { { "name", p.Name }, { "bands", p.Bands.Select(b => (object)b.Json()).ToList() } }).ToList() },
            };
        }

        public ApiResult Handle(string path, Dictionary<string, object> body)
        {
            if (path != "/api/headset") return new ApiResult(false, "Unknown request for this device.");
            if (!Connected) return new ApiResult(false, "The headset is off or out of range.");
            string setting = body.ContainsKey("setting") ? Convert.ToString(body["setting"]) : "";
            object v;
            body.TryGetValue("value", out v);
            bool on = v is bool ? (bool)v : (v is Dictionary<string, object> ? false : Convert.ToInt32(v ?? 0) != 0);
            int n = v is bool ? ((bool)v ? 1 : 0) : (v is Dictionary<string, object> ? 0 : Convert.ToInt32(v ?? 0));
            bool ok;
            string msg;
            switch (setting)
            {
                case "eq":
                    int slot = Math.Max(1, Math.Min(3, n)); // the headset numbers its presets 1..3
                    ok = Cmd(Eq_, SelectEq, (byte)slot) != null;
                    if (ok) EqSlot = slot;
                    msg = "EQ preset " + slot + ".";
                    break;
                case "noiseCancelling":
                    ok = Cmd(Headset, Enc, (byte)(on ? 1 : 0)) != null;
                    if (ok) EncOn = on;
                    msg = "Mic noise cancelling " + (on ? "on." : "off.");
                    break;
                case "light":
                    ok = Cmd(Effect, SelectEffectSlot, (byte)(on ? 1 : 0)) != null;
                    if (ok) LightOn = on;
                    msg = "Lighting " + (on ? "on." : "off.");
                    break;
                case "eqBands":
                    {
                        var d = v as Dictionary<string, object>;
                        int eqSlot = d != null && d.ContainsKey("slot") ? Convert.ToInt32(d["slot"]) : 0;
                        if (eqSlot < 1 || eqSlot > 3) return new ApiResult(false, "Pick preset 1, 2 or 3.");
                        bool save = d.ContainsKey("save") && Convert.ToBoolean(d["save"]);
                        var bands = new List<EqBand>();
                        var arr = d.ContainsKey("bands") ? d["bands"] as ArrayList : null;
                        if (arr != null)
                            foreach (Dictionary<string, object> b in arr)
                                bands.Add(new EqBand { Type = Convert.ToInt32(b["type"]), Freq = Convert.ToDouble(b["freq"]), Gain = Convert.ToDouble(b["gain"]), Q = Convert.ToDouble(b["q"]) });
                        ok = WriteEq((byte)eqSlot, d.ContainsKey("name") ? Convert.ToString(d["name"]) : "Custom", bands, save);
                        msg = save ? "Saved to preset " + eqSlot + " on the headset." : "";
                        break;
                    }
                case "sidetone":
                    ok = SetSidetone(Math.Max(0, Math.Min(100, n)));
                    msg = "Sidetone " + LevelFromCode(SidetoneCode) + "%.";
                    break;
                default:
                    return new ApiResult(false, "Unknown setting.");
            }
            return ok ? new ApiResult(true, msg) : new ApiResult(false, "The headset didn't answer.");
        }

        /// <summary>Sidetone goes in relative steps (at most 50 per packet), like Adjust Pro does it.</summary>
        bool SetSidetone(int level)
        {
            int target = CodeFromLevel(level);
            int current = SidetoneCode > 0 && SidetoneCode < 50 ? 0 : SidetoneCode;
            int delta = target - current;
            while (delta != 0)
            {
                int steps = Math.Min(Math.Abs(delta), StMaxSteps);
                var r = Cmd(Headset, SideTone, delta > 0 ? StUp : StDown, (byte)steps);
                if (r == null) return false;
                SidetoneOn = r[3] == 1;
                SidetoneCode = r[4];
                int before = delta;
                delta = target - SidetoneCode;
                if (Math.Sign(delta) != Math.Sign(before) || Math.Abs(delta) >= Math.Abs(before)) break; // headset clamped
            }
            return true;
        }

        public void Dispose() { _p.Dispose(); }
    }

    // ================================================================ discovery + simulations

    internal static class OtherDevices
    {
        static string KeyFor(string prefix, int pid, string path)
        {
            return prefix + pid.ToString("X4") + "@" + ((uint)path.ToLowerInvariant().GetHashCode()).ToString("X8");
        }

        static string _lastKeychronLog;

        public static List<IOtherDevice> Discover(List<string> unsupported)
        {
            var found = new List<IOtherDevice>();
            // Everything that looks like a Keychron, for the log: by vendor id, or by name (older non-QMK models use other ids).
            var kc = HidEnumerator.List(0).Where(i => i.Vid == ViaKeyboard.VID || (i.Product ?? "").IndexOf("keychron", StringComparison.OrdinalIgnoreCase) >= 0).ToList();
            string summary = string.Join("; ", kc.Select(i => (i.Product ?? "?") + " " + i.Vid.ToString("X4") + ":" + i.Pid.ToString("X4") + " page " + i.UsagePage.ToString("X4") + "/" + i.Usage.ToString("X2")).ToArray());
            if (summary != _lastKeychronLog) { Log.Write("keychron collections: " + (summary.Length > 0 ? summary : "none")); _lastKeychronLog = summary; }
            foreach (var g in kc.GroupBy(i => ((long)i.Vid << 16) | i.Pid))
            {
                var first = g.First();
                string name = first.Product ?? "Keychron keyboard";
                string id = first.Vid.ToString("X4") + ":" + first.Pid.ToString("X4");
                var raw = g.FirstOrDefault(i => i.UsagePage == ViaKeyboard.UsagePage && i.Usage == ViaKeyboard.UsageId);
                if (first.Vid != ViaKeyboard.VID)
                    unsupported.Add(name + " (" + id + ") · this firmware isn't QMK/VIA, so its lighting can't be changed from a computer");
                else if (raw == null)
                    unsupported.Add(name + " (" + id + ") · no VIA connection: connect the keyboard with its USB cable (VIA doesn't work over Bluetooth), or update it to Keychron's QMK firmware");
                else if (ViaDef.Find(raw.Vid, raw.Pid) == null)
                    unsupported.Add(name + " (" + id + ") · this model (or its wireless receiver) isn't in the VIA list yet; connect the keyboard itself with its USB cable");
            }
            foreach (var i in kc.Where(i => i.Vid == ViaKeyboard.VID && i.UsagePage == ViaKeyboard.UsagePage && i.Usage == ViaKeyboard.UsageId))
            {
                var def = ViaDef.Find(i.Vid, i.Pid);
                if (def == null) continue;
                try { found.Add(new ViaKeyboard(new HidPipe(i), def, KeyFor("VIA", i.Pid, i.Path))); }
                catch (Exception ex) { Log.Write("keychron: " + ex.Message); }
            }
            var scape = HidEnumerator.List(ScapeHeadset.VID)
                .Where(i => i.UsagePage == ScapeHeadset.UsagePage && i.Usage == ScapeHeadset.UsageId && (i.Pid == ScapeHeadset.HeadsetPid || i.Pid == ScapeHeadset.DonglePid))
                .OrderBy(i => i.Pid == ScapeHeadset.HeadsetPid ? 0 : 1) // the cable beats the dongle when both are plugged in
                .FirstOrDefault();
            if (scape != null)
            {
                try { found.Add(new ScapeHeadset(new HidPipe(scape), KeyFor("FD", scape.Pid, scape.Path), scape.Pid == ScapeHeadset.DonglePid, scape.Pid)); }
                catch (Exception ex) { Log.Write("scape: " + ex.Message); }
            }
            return found;
        }

        public static IEnumerable<string> Paths()
        {
            return HidEnumerator.List(ViaKeyboard.VID).Concat(HidEnumerator.List(ScapeHeadset.VID)).Select(i => i.Path);
        }

        public static List<IOtherDevice> Demo()
        {
            var list = new List<IOtherDevice>();
            var def = ViaDef.Find(0x3434, 0x0250) ?? ViaDef.All.Values.Where(d => d.Name.StartsWith("Keychron V6")).OrderBy(d => d.Pid).FirstOrDefault();
            if (def != null) list.Add(new ViaKeyboard(new DemoVia(def.Rows > 0 ? def.Rows : 6, def.Cols > 0 ? def.Cols : 21), def, "DEMO-VIA"));
            list.Add(new ScapeHeadset(new DemoScape(), "DEMO-SCAPE", true, ScapeHeadset.DonglePid));
            return list;
        }
    }

    internal class DemoVia : IReportPipe
    {
        readonly Dictionary<int, byte[]> _v = new Dictionary<int, byte[]> { { 0x301, new byte[] { 200 } }, { 0x302, new byte[] { 4 } }, { 0x303, new byte[] { 128 } }, { 0x304, new byte[] { 85, 255 } } };
        byte[] _reply;
        public const int DemoLayers = 4;
        readonly int _rows, _cols;
        readonly byte[] _keymap, _macros = new byte[1024];
        readonly Dictionary<int, ushort> _enc = new Dictionary<int, ushort>();
        int _debType, _debTime = 5, _nkro = 1, _rate = 3, _lpmB = 300, _lpmI = 1800;

        public DemoVia() : this(6, 21) { }

        public DemoVia(int rows, int cols)
        {
            _rows = rows; _cols = cols;
            // A typical row-by-row ANSI order on the base layers, media keys on the Fn layers' F-row, the rest transparent.
            var kc = new[]
            {
                new ushort[] { 0x29, 0x3A, 0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x40, 0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x7E00, 0x7E01, 0x7E02, 0x7E03, 0x7E04 },
                new ushort[] { 0x35, 0x1E, 0x1F, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x2D, 0x2E, 0x2A, 0x49, 0x4A, 0x4B, 0x53, 0x54, 0x55, 0x56 },
                new ushort[] { 0x2B, 0x14, 0x1A, 0x08, 0x15, 0x17, 0x1C, 0x18, 0x0C, 0x12, 0x13, 0x2F, 0x30, 0x31, 0x4C, 0x4D, 0x4E, 0x5F, 0x60, 0x61, 0x57 },
                new ushort[] { 0x39, 0x04, 0x16, 0x07, 0x09, 0x0A, 0x0B, 0x0D, 0x0E, 0x0F, 0x33, 0x34, 0x00, 0x28, 0x00, 0x00, 0x00, 0x5C, 0x5D, 0x5E, 0x00 },
                new ushort[] { 0xE1, 0x00, 0x1D, 0x1B, 0x06, 0x19, 0x05, 0x11, 0x10, 0x36, 0x37, 0x38, 0x00, 0xE5, 0x00, 0x52, 0x00, 0x59, 0x5A, 0x5B, 0x58 },
                new ushort[] { 0xE0, 0xE3, 0xE2, 0x00, 0x00, 0x00, 0x2C, 0x00, 0x00, 0x00, 0xE6, 0x5221, 0xE4, 0x50, 0x51, 0x4F, 0x00, 0x62, 0x00, 0x63, 0x00 },
            };
            var fn = new ushort[] { 0xC1, 0xC2, 0x7820, 0x7821, 0x7E05, 0x7E06, 0xAE, 0xAC, 0xAD, 0xA8, 0xAA, 0xA9 };
            _keymap = new byte[DemoLayers * rows * cols * 2];
            for (int l = 0; l < DemoLayers; l++)
                for (int r = 0; r < rows; r++)
                    for (int c = 0; c < cols; c++)
                    {
                        ushort b = r < kc.Length && c < kc[r].Length ? kc[r][c] : (ushort)0;
                        ushort code = l == 0 || l == 2 ? b : (r == 0 && c >= 1 && c <= 12 ? fn[c - 1] : (ushort)1);
                        int i = ((l * rows + r) * cols + c) * 2;
                        _keymap[i] = (byte)(code >> 8); _keymap[i + 1] = (byte)code;
                    }
            var hello = System.Text.Encoding.ASCII.GetBytes("Hello from RazerLite!");
            Array.Copy(hello, _macros, hello.Length);
            var m1 = new byte[] { 1, 2, 0xE0, 1, 2, 0xE1, 1, 1, 0x29, 1, 3, 0xE1, 1, 3, 0xE0 };
            Array.Copy(m1, 0, _macros, hello.Length + 1, m1.Length);
        }

        public bool Write(byte[] report)
        {
            var d = report.Skip(1).ToArray();
            var r = new byte[33];
            Array.Copy(d, 0, r, 1, Math.Min(32, d.Length));
            int off = d.Length > 3 ? (d[1] << 8) | d[2] : 0;
            switch (d[0])
            {
                case 0x01: r[2] = 0; r[3] = 12; break;
                case 0x02: r[3] = 0; r[4] = 1; r[5] = 2; r[6] = 3; break;
                case 0x08: { byte[] v; if (!_v.TryGetValue((d[1] << 8) | d[2], out v)) v = new byte[2]; Array.Copy(v, 0, r, 4, v.Length); break; }
                case 0x07: _v[(d[1] << 8) | d[2]] = d.Skip(3).Take(d[2] == 4 ? 2 : 1).ToArray(); break;
                case 0x09: break;
                case 0x11: r[2] = DemoLayers; break;
                case 0x12: for (int i = 0; i < d[3]; i++) r[5 + i] = off + i < _keymap.Length ? _keymap[off + i] : (byte)0; break;
                case 0x0E: for (int i = 0; i < d[3]; i++) r[5 + i] = off + i < _macros.Length ? _macros[off + i] : (byte)0; break;
                case 0x0F: for (int i = 0; i < d[3]; i++) if (off + i < _macros.Length) _macros[off + i] = d[4 + i]; break;
                case 0x05: { int i = ((d[1] * _rows + d[2]) * _cols + d[3]) * 2; if (i + 1 < _keymap.Length) { _keymap[i] = d[4]; _keymap[i + 1] = d[5]; } break; }
                case 0x14: { ushort v; if (!_enc.TryGetValue((d[1] << 16) | (d[2] << 8) | d[3], out v)) v = (ushort)(d[3] == 0 ? 0xAA : 0xA9); r[5] = (byte)(v >> 8); r[6] = (byte)v; break; }
                case 0x15: _enc[(d[1] << 16) | (d[2] << 8) | d[3]] = (ushort)((d[4] << 8) | d[5]); break;
                case 0x0C: r[2] = 16; break;
                case 0x0D: r[2] = (byte)(_macros.Length >> 8); r[3] = (byte)_macros.Length; break;
                case 0xA0: r[2] = 2; r[4] = 2; break;
                case 0xA7:
                    r[3] = 0;
                    switch (d[1])
                    {
                        case 0x01: r[6] = (1 << 2) | (1 << 4) | (1 << 5) | (1 << 7); break;
                        case 0x05: r[5] = (byte)_debType; r[6] = (byte)_debTime; break;
                        case 0x06: _debType = d[2]; _debTime = d[3]; break;
                        case 0x12: r[4] = (byte)(_nkro | 2); break;
                        case 0x13: _nkro = d[2]; break;
                        case 0x0D: r[4] = (byte)_rate; r[5] = 0x7F; break;
                        case 0x0E: _rate = d[2]; break;
                        case 0x0B: r[4] = (byte)_lpmB; r[5] = (byte)(_lpmB >> 8); r[6] = (byte)_lpmI; r[7] = (byte)(_lpmI >> 8); break;
                        case 0x0C: _lpmB = d[2] | (d[3] << 8); _lpmI = d[4] | (d[5] << 8); break;
                        default: r[1] = 0xFF; break;
                    }
                    break;
                default: r[1] = 0xFF; break;
            }
            _reply = r;
            return true;
        }
        public byte[] Read(int timeoutMs) { var r = _reply; _reply = null; return r; }
        public void Dispose() { }
    }

    internal class DemoScape : IReportPipe
    {
        readonly byte[] _st = new byte[41];
        byte[] _reply;
        readonly byte[][] _eq = new byte[6][];
        readonly string[] _names = { "", "Balance", "", "", "", "" };
        byte[] _pending = new byte[61];

        static byte[] Preset(int slot, params double[][] bands)
        {
            var v = new List<byte> { (byte)((slot << 4) | 7) };
            for (int i = 0; i < 5; i++)
            {
                var b = i < bands.Length ? bands[i] : null;
                int f = b == null ? 32 : (int)b[1];
                v.AddRange(new byte[] { (byte)(b == null ? 0 : 1), (byte)(b == null ? 0 : (int)b[0]), (byte)f, (byte)(f >> 8) });
                v.AddRange(BitConverter.GetBytes((float)(b == null ? 0 : b[2])));
                v.AddRange(BitConverter.GetBytes((float)(b == null ? 0.5 : b[3])));
            }
            return v.ToArray();
        }
        public DemoScape()
        {
            _eq[1] = Preset(1, new double[] { 1, 120, 3, 0.7 }, new double[] { 0, 3000, -2, 1.2 }, new double[] { 2, 9000, 2, 0.7 });
            _eq[2] = new byte[61]; _eq[3] = new byte[61];
            _eq[4] = Preset(4, new double[] { 0, 2500, 4, 1 }, new double[] { 1, 150, -3, 0.7 });
            _eq[5] = Preset(5, new double[] { 1, 90, 6, 0.7 }, new double[] { 0, 1200, -1.5, 0.9 });
            Init();
        }
        void Init() { _st[5] = 1; _st[4] = 1; _st[6] = 1; _st[14] = 82; _st[15] = 1; _st[16] = 60; _st[19] = 1; }
        public bool Write(byte[] report)
        {
            byte t = report[1], c = report[2];
            var r = new List<byte> { 2, t, c, 0 };
            if (t == 17 && c == 33) r.Add(1);
            else if (t == 241 && c == 33) { r = new List<byte> { 2 }; r.AddRange(_st); r[1] = t; r[2] = c; r[3] = 0; }
            else if (t == 241 && c == 1) r.AddRange(System.Text.Encoding.ASCII.GetBytes("1.2.7\0"));
            else if (t == 167 && c == 7) _st[5] = report[3];
            else if (t == 167 && c == 4)
            {
                int slot = Math.Min(5, (int)report[3]);
                if (report[4] == 0) { r = new List<byte> { 2, t, c }; r.AddRange(_eq[slot]); }
                else { r = new List<byte> { 2, t, c, 0, (byte)_names[slot].Length }; r.AddRange(_names[slot].Select(ch => (byte)ch)); }
            }
            else if (t == 167 && c == 1) _pending = report.Skip(3).Take(61).ToArray();
            else if (t == 167 && c == 3 && report[4] == 2)
            {
                int slot = Math.Min(3, (int)report[3]);
                _eq[slot] = _pending;
                _names[slot] = new string(report.Skip(10).Take(report[9]).Select(b => (char)b).ToArray());
            }
            else if (t == 241 && c == 54) _st[19] = report[3];
            else if (t == 164 && c == 4) _st[6] = report[3];
            else if (t == 241 && c == 52)
            {
                int code = _st[16], s = report[4];
                if (report[3] == 2) code = code == 0 ? 50 + Math.Max(0, s - 1) : code + s;
                else if (report[3] == 3) code = code - s < 50 ? 0 : code - s;
                _st[16] = (byte)Math.Max(0, Math.Min(100, code));
                _st[15] = (byte)(_st[16] > 0 ? 1 : 0);
                r = new List<byte> { 2, t, c, 0, _st[15], _st[16] };
            }
            while (r.Count < 64) r.Add(0);
            _reply = r.ToArray();
            return true;
        }
        public byte[] Read(int timeoutMs) { var r = _reply; _reply = null; return r; }
        public void Dispose() { }
    }
}
