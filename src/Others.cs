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
        public int Vid, Pid;
        public string Name;
        public List<ViaControl> Controls = new List<ViaControl>();

        static Dictionary<long, ViaDef> _all;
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
                   CustomSet = 0x07, CustomGet = 0x08, CustomSave = 0x09, Unhandled = 0xFF;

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
            };
        }

        public ApiResult Handle(string path, Dictionary<string, object> body)
        {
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

    internal class ScapeHeadset : IOtherDevice
    {
        public const int VID = 0x36BC, HeadsetPid = 0x2001, DonglePid = 0x0001;
        public const int UsagePage = 0xFF00, UsageId = 0x01;
        const byte ReportId = 2;
        const byte Headset = 241, Dongle = 17, Eq = 167, Effect = 164;
        const byte GetFw = 1, GetState = 33, SideTone = 52, Enc = 54, SelectEq = 7, SelectEffectSlot = 4;
        const byte StUp = 2, StDown = 3;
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
        }

        public void Fill(Dictionary<string, object> j)
        {
            j["headset"] = new Dictionary<string, object>
            {
                { "connected", Connected }, { "eqSlot", EqSlot }, { "lightOn", LightOn }, { "micMuted", MicMuted }, { "boomMic", BoomMic },
                { "sidetone", SidetoneOn || SidetoneCode > 0 ? LevelFromCode(SidetoneCode) : 0 },
                { "noiseCancelling", EncOn }, { "viaDongle", _dongle },
            };
        }

        public ApiResult Handle(string path, Dictionary<string, object> body)
        {
            if (path != "/api/headset") return new ApiResult(false, "Unknown request for this device.");
            if (!Connected) return new ApiResult(false, "The headset is off or out of range.");
            string setting = body.ContainsKey("setting") ? Convert.ToString(body["setting"]) : "";
            object v;
            body.TryGetValue("value", out v);
            bool on = v is bool ? (bool)v : Convert.ToInt32(v ?? 0) != 0;
            int n = v is bool ? ((bool)v ? 1 : 0) : Convert.ToInt32(v ?? 0);
            bool ok;
            string msg;
            switch (setting)
            {
                case "eq":
                    int slot = Math.Max(1, Math.Min(3, n)); // the headset numbers its presets 1..3
                    ok = Cmd(Eq, SelectEq, (byte)slot) != null;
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
            var def = ViaDef.All.Values.Where(d => d.Name.StartsWith("Keychron V6")).OrderBy(d => d.Pid).FirstOrDefault();
            if (def != null) list.Add(new ViaKeyboard(new DemoVia(), def, "DEMO-VIA"));
            list.Add(new ScapeHeadset(new DemoScape(), "DEMO-SCAPE", true, ScapeHeadset.DonglePid));
            return list;
        }
    }

    internal class DemoVia : IReportPipe
    {
        readonly Dictionary<int, byte[]> _v = new Dictionary<int, byte[]> { { 0x301, new byte[] { 200 } }, { 0x302, new byte[] { 4 } }, { 0x303, new byte[] { 128 } }, { 0x304, new byte[] { 85, 255 } } };
        byte[] _reply;
        public bool Write(byte[] report)
        {
            var d = report.Skip(1).ToArray();
            var r = new byte[33];
            Array.Copy(d, 0, r, 1, Math.Min(32, d.Length));
            switch (d[0])
            {
                case 0x01: r[2] = 0; r[3] = 12; break;
                case 0x02: r[3] = 0; r[4] = 1; r[5] = 2; r[6] = 3; break;
                case 0x08: { byte[] v; if (!_v.TryGetValue((d[1] << 8) | d[2], out v)) v = new byte[2]; Array.Copy(v, 0, r, 4, v.Length); break; }
                case 0x07: _v[(d[1] << 8) | d[2]] = d.Skip(3).Take(d[2] == 4 ? 2 : 1).ToArray(); break;
                case 0x09: break;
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
        public DemoScape() { _st[5] = 1; _st[4] = 1; _st[6] = 1; _st[14] = 82; _st[15] = 1; _st[16] = 60; _st[19] = 1; }
        public bool Write(byte[] report)
        {
            byte t = report[1], c = report[2];
            var r = new List<byte> { 2, t, c, 0 };
            if (t == 17 && c == 33) r.Add(1);
            else if (t == 241 && c == 33) { r = new List<byte> { 2 }; r.AddRange(_st); r[1] = t; r[2] = c; r[3] = 0; }
            else if (t == 241 && c == 1) r.AddRange(System.Text.Encoding.ASCII.GetBytes("1.2.7\0"));
            else if (t == 167 && c == 7) _st[5] = report[3];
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
