using System;
using System.Collections;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Threading;
using System.Web.Script.Serialization;
using Microsoft.Win32.SafeHandles;

namespace RazerLite
{
    /// <summary>One protocol step from devices.json: call a Chroma builder, set the transaction id, send.</summary>
    internal class Step
    {
        public string Fn;
        public byte Tid;
        public List<Dictionary<string, object>> Args;
    }

    internal class DeviceSpec
    {
        public int Pid;
        public string Name, Type, Driver, Connection, Link, Unsupported;
        public int DpiMax;
        public int[] PollRates;
        public int[] WaveDirs;
        public Dictionary<string, List<Step>> Read = new Dictionary<string, List<Step>>();
        public Dictionary<string, List<Step>> Write = new Dictionary<string, List<Step>>();

        public bool CanRead(string a) { return Read.ContainsKey(a) && RazerDevice.HasBuilders(Read[a]); }
        public bool CanWrite(string a) { return Write.ContainsKey(a) && RazerDevice.HasBuilders(Write[a]); }
    }

    /// <summary>The device table generated from OpenRazer (tools/gen_devices.py), embedded as a resource.</summary>
    internal static class DeviceDb
    {
        static Dictionary<int, DeviceSpec> _byPid;

        public static Dictionary<int, DeviceSpec> All
        {
            get
            {
                if (_byPid == null) _byPid = Load();
                return _byPid;
            }
        }

        public static DeviceSpec Find(int pid)
        {
            DeviceSpec s;
            return All.TryGetValue(pid, out s) ? s : null;
        }

        static Dictionary<int, DeviceSpec> Load()
        {
            string json;
            using (var s = Assembly.GetExecutingAssembly().GetManifestResourceStream("RazerLite.devices.json"))
            using (var r = new StreamReader(s)) json = r.ReadToEnd();
            var ser = new JavaScriptSerializer { MaxJsonLength = int.MaxValue };
            var root = ser.Deserialize<Dictionary<string, object>>(json);
            var recipes = new List<List<Step>>();
            foreach (ArrayList rec in (ArrayList)root["recipes"])
            {
                var steps = new List<Step>();
                foreach (Dictionary<string, object> st in rec)
                {
                    var args = new List<Dictionary<string, object>>();
                    foreach (Dictionary<string, object> a in (ArrayList)st["args"]) args.Add(a);
                    steps.Add(new Step { Fn = (string)st["fn"], Tid = Convert.ToByte(st["tid"]), Args = args });
                }
                recipes.Add(steps);
            }
            var map = new Dictionary<int, DeviceSpec>();
            foreach (Dictionary<string, object> d in (ArrayList)root["devices"])
            {
                var spec = new DeviceSpec
                {
                    Pid = Convert.ToInt32(d["pid"]),
                    Name = (string)d["name"],
                    Type = (string)d["type"],
                    Driver = (string)d["driver"],
                    Connection = d.ContainsKey("connection") ? d["connection"] as string : null,
                    Link = d.ContainsKey("link") ? d["link"] as string : null,
                    Unsupported = d.ContainsKey("unsupported") ? d["unsupported"] as string : null,
                    DpiMax = d.ContainsKey("dpiMax") && d["dpiMax"] != null ? Convert.ToInt32(d["dpiMax"]) : 0,
                    PollRates = Ints(d, "pollRates"),
                    WaveDirs = Ints(d, "waveDirs"),
                };
                foreach (var kv in (Dictionary<string, object>)d["features"])
                {
                    var f = (Dictionary<string, object>)kv.Value;
                    if (f.ContainsKey("r")) spec.Read[kv.Key] = recipes[Convert.ToInt32(f["r"])];
                    if (f.ContainsKey("w")) spec.Write[kv.Key] = recipes[Convert.ToInt32(f["w"])];
                }
                if (!map.ContainsKey(spec.Pid)) map[spec.Pid] = spec;
            }
            return map;
        }

        static int[] Ints(Dictionary<string, object> d, string k)
        {
            object o;
            if (!d.TryGetValue(k, out o) || o == null) return null;
            var l = o as ArrayList;
            return l == null ? null : l.Cast<object>().Select(x => Convert.ToInt32(x)).ToArray();
        }
    }

    // ------------------------------------------------------------------ lighting model

    internal class LightZone
    {
        public string Id;       // "" for the main matrix, otherwise logo / scroll / backlight / left / right / charging ...
        public string Label;
        public List<string> Effects = new List<string>();
        public string BrightnessAttr;
    }

    internal static class Lighting
    {
        public static readonly string[] ZonePrefixes = { "", "backlight_", "logo_", "scroll_", "left_", "right_", "charging_", "fast_charging_", "fully_charged_" };
        public static readonly string[] EffectOrder = { "static", "spectrum", "wave", "wheel", "breath", "reactive", "starlight", "blinking", "none" };

        public static string ZoneLabel(string id, string type)
        {
            switch (id)
            {
                case "": return type == "keyboard" ? "Keyboard" : type == "mousemat" ? "Mouse mat" : "Lighting";
                case "backlight": return "Backlight";
                case "logo": return "Logo";
                case "scroll": return "Scroll wheel";
                case "left": return "Left strip";
                case "right": return "Right strip";
                case "charging": return "While charging";
                case "fast_charging": return "Fast charging";
                case "fully_charged": return "Fully charged";
                default: return id;
            }
        }

        public static List<LightZone> Zones(DeviceSpec spec)
        {
            var zones = new List<LightZone>();
            foreach (var p in ZonePrefixes)
            {
                var z = new LightZone { Id = p.TrimEnd('_'), Label = ZoneLabel(p.TrimEnd('_'), spec.Type) };
                foreach (var e in EffectOrder)
                    if (spec.CanWrite(p + "matrix_effect_" + e)) z.Effects.Add(e);
                foreach (var b in new[] { p + "led_brightness", p + "matrix_brightness" })
                    if (spec.CanWrite(b)) { z.BrightnessAttr = b; break; }
                if (z.Effects.Count > 0 || z.BrightnessAttr != null) zones.Add(z);
            }
            return zones;
        }
    }

    // ------------------------------------------------------------------ devices

    internal interface IRazerDevice : IDisposable
    {
        string Key { get; }
        DeviceSpec Spec { get; }
        string Connection { get; }
        bool Broken { get; }
        string StatusText { get; }
        bool Probe();
        byte[] Exec(string attr, bool write, Dictionary<string, object> p);
    }

    /// <summary>A real Razer device: runs the recipe steps over HID feature reports.</summary>
    internal class RazerDevice : IRazerDevice
    {
        public const ushort VID = 0x1532;
        readonly object _lock = new object();
        SafeFileHandle _h;
        int _ioFailures;

        public HidInfo Info { get; private set; }
        public DeviceSpec Spec { get; private set; }
        public string Key { get { return Spec.Pid.ToString("X4") + "@" + Info.Path.GetHashCode().ToString("X8"); } }
        public byte LastStatus { get; private set; }
        public bool Broken { get; private set; }

        public string Connection { get { return Describe(Spec, Info.IsBluetooth); } }

        /// <summary>"Wired", "Wireless · HyperSpeed", "Wireless · Bluetooth", ... for the UI.</summary>
        public static string Describe(DeviceSpec spec, bool bluetooth)
        {
            if (bluetooth || spec.Link == "bluetooth") return "Wireless · Bluetooth";
            switch (spec.Link)
            {
                case "wired": return "Wired";
                case "hyperspeed": return "Wireless · HyperSpeed";
                case "hyperpolling": return "Wireless · HyperPolling";
                case "2.4ghz": return "Wireless · 2.4 GHz";
            }
            return spec.Type == "mouse" || spec.Type == "keyboard" ? "Wired" : "USB";
        }

        public RazerDevice(HidInfo info, DeviceSpec spec, SafeFileHandle h) { Info = info; Spec = spec; _h = h; }

        /// <summary>Lists Razer devices: supported ones by HID collection, plus PIDs we know but can't drive.</summary>
        public static List<IRazerDevice> Discover(out List<string> unsupported)
        {
            unsupported = new List<string>();
            var all = HidEnumerator.List(VID);
            var found = new List<IRazerDevice>();
            var seenPids = new HashSet<int>();
            foreach (var g in all.GroupBy(i => (int)i.Pid))
            {
                var spec = DeviceDb.Find(g.Key);
                if (spec == null || spec.Unsupported != null)
                {
                    string name = spec != null ? spec.Name : "Razer device 1532:" + g.Key.ToString("X4");
                    unsupported.Add(name + (spec != null && spec.Unsupported != null ? " · " + spec.Unsupported : " · not in the device list"));
                    continue;
                }
                RazerDevice fallback = null;
                bool ok = false;
                foreach (var info in g.Where(i => i.FeatureLength == 91))
                {
                    var h = HidEnumerator.Open(info.Path);
                    if (h.IsInvalid) { h.Dispose(); continue; }
                    var d = new RazerDevice(info, spec, h);
                    if (d.Probe())
                    {
                        if (fallback != null) fallback.Dispose();
                        found.Add(d); ok = true; break;
                    }
                    if (fallback == null) fallback = d; else d.Dispose();
                }
                if (!ok && fallback != null) found.Add(fallback); // present but asleep / not answering
                seenPids.Add(g.Key);
            }
            return found;
        }

        public bool Probe()
        {
            return Exec("firmware_version", false, null) != null;
        }

        public string StatusText
        {
            get
            {
                switch (LastStatus)
                {
                    case 0x02: return "OK";
                    case 0x03: return "the device reported an error";
                    case 0x04: return "no response (device off or asleep?)";
                    case 0x05: return "not supported by this device";
                    case 0xFF: return "communication failed";
                    default: return "no response";
                }
            }
        }

        /// <summary>Runs the recipe for a feature. Returns the 80 argument bytes of the last reply, or null.</summary>
        public byte[] Exec(string attr, bool write, Dictionary<string, object> p)
        {
            List<Step> steps;
            var table = write ? Spec.Write : Spec.Read;
            if (!table.TryGetValue(attr, out steps))
            {
                // Firmware is answered by every device; fall back to the standard request.
                if (attr != "firmware_version") return null;
                steps = new List<Step> { new Step { Fn = "razer_chroma_standard_get_firmware_version", Tid = DefaultTid(), Args = new List<Dictionary<string, object>>() } };
            }
            byte[] last = null;
            foreach (var st in steps)
            {
                var report = Build(st, p ?? new Dictionary<string, object>());
                if (report == null) return null;
                report.transaction_id = st.Tid;
                last = Send(report);
                if (last == null) return null;
            }
            return last;
        }

        byte DefaultTid()
        {
            foreach (var kv in Spec.Read) if (kv.Value.Count > 0) return kv.Value[0].Tid;
            return 0xFF;
        }

        static readonly Dictionary<string, MethodInfo> Methods =
            typeof(Chroma).GetMethods(BindingFlags.Public | BindingFlags.Static).GroupBy(m => m.Name).ToDictionary(g => g.Key, g => g.First());

        public static bool HasBuilders(List<Step> steps) { return steps.All(x => Methods.ContainsKey(x.Fn)); }

        public static RazerReport Build(Step st, Dictionary<string, object> p)
        {
            string fn = st.Fn;
            object variant;
            // Breathing and starlight come in single / dual / random flavours; the recipe names one of them.
            if (p.TryGetValue("variant", out variant) && variant != null && (fn.Contains("_breathing_") || fn.Contains("_starlight_")))
            {
                string v = (string)variant;
                foreach (var suffix in new[] { "_single", "_dual", "_random" })
                    if (fn.EndsWith(suffix)) { fn = fn.Substring(0, fn.Length - suffix.Length) + "_" + v; break; }
            }
            MethodInfo m;
            if (!Methods.TryGetValue(fn, out m)) return null;
            var pars = m.GetParameters();
            // A variant switch can change the parameter count (single has 1 colour, random none).
            var values = new object[pars.Length];
            int rgbSeen = 0;
            for (int i = 0; i < pars.Length; i++)
            {
                var pt = pars[i].ParameterType;
                Dictionary<string, object> a = i < st.Args.Count ? st.Args[i] : null;
                object raw = null;
                if (pt == typeof(RazerRgb))
                {
                    int idx = a != null && a.ContainsKey("rgb") ? Convert.ToInt32(a["rgb"]) : rgbSeen;
                    rgbSeen = idx + 1;
                    object c;
                    values[i] = p.TryGetValue("rgb" + idx, out c) ? (RazerRgb)c : new RazerRgb(0x44, 0xD6, 0x2C);
                    continue;
                }
                if (pt == typeof(ushort[])) { object d; values[i] = p.TryGetValue("dpi", out d) ? d : new ushort[0]; continue; }
                if (a != null && a.ContainsKey("c")) raw = a["c"];
                else
                {
                    string name = a != null && a.ContainsKey("v") ? (string)a["v"] : pars[i].Name;
                    if (!p.TryGetValue(name, out raw) && !p.TryGetValue(pars[i].Name, out raw))
                    {
                        if (a != null && a.ContainsKey("c")) raw = a["c"];
                        else if (pars[i].Name == "variable_storage") raw = 1;
                        else if (pars[i].Name == "led_id" && i < st.Args.Count) raw = 0;
                        else return null;
                    }
                }
                values[i] = Convert.ChangeType(raw, pt);
            }
            return (RazerReport)m.Invoke(null, values);
        }

        byte[] Send(RazerReport report)
        {
            lock (_lock)
            {
                if (_h == null || _h.IsInvalid || _h.IsClosed) { Broken = true; return null; }
                var buf = report.ToFeature();
                for (int attempt = 0; attempt < 2; attempt++)
                {
                    if (!NativeHid.HidD_SetFeature(_h, buf, buf.Length))
                    {
                        if (++_ioFailures >= 3) Broken = true;
                        LastStatus = 0xFF;
                        Thread.Sleep(30);
                        continue;
                    }
                    _ioFailures = 0;
                    for (int poll = 0; poll < 14; poll++)
                    {
                        Thread.Sleep(poll == 0 ? 20 : 15);
                        var resp = new byte[91];
                        if (!NativeHid.HidD_GetFeature(_h, resp, resp.Length)) { LastStatus = 0xFF; break; }
                        byte st = resp[1];
                        LastStatus = st;
                        if (st == 0x00 || st == 0x01) continue;           // busy
                        if (st == 0x02)
                        {
                            if (resp[7] == report.command_class && resp[8] == report.command_id)
                            {
                                var a = new byte[80];
                                Array.Copy(resp, 9, a, 0, 80);
                                return a;
                            }
                            continue;                                       // stale reply
                        }
                        return null;                                        // failure / timeout / not supported
                    }
                }
                return null;
            }
        }

        public void Dispose()
        {
            lock (_lock) { if (_h != null) { _h.Dispose(); _h = null; } }
        }
    }

    /// <summary>
    /// High-level operations on top of the recipes. Reply layouts follow the matching
    /// razer_attr_read_* functions in the OpenRazer drivers.
    /// </summary>
    internal static class Ops
    {
        static string ReadFn(IRazerDevice d, string attr)
        {
            List<Step> s;
            return d.Spec.Read.TryGetValue(attr, out s) && s.Count > 0 ? s[s.Count - 1].Fn : "";
        }

        public static string Firmware(IRazerDevice d)
        {
            var a = d.Exec("firmware_version", false, null);
            return a == null ? null : "v" + a[0] + "." + a[1].ToString("00");
        }

        public static int Battery(IRazerDevice d)
        {
            if (!d.Spec.CanRead("charge_level")) return -1;
            var a = d.Exec("charge_level", false, null);
            return a == null ? -1 : (int)Math.Round(a[1] * 100.0 / 255.0);
        }

        public static int Charging(IRazerDevice d)
        {
            if (!d.Spec.CanRead("charge_status")) return -1;
            var a = d.Exec("charge_status", false, null);
            return a == null ? -1 : (a[1] == 1 ? 1 : 0);
        }

        public static int GetDpi(IRazerDevice d)
        {
            if (!d.Spec.CanRead("dpi")) return 0;
            var a = d.Exec("dpi", false, null);
            if (a == null) return 0;
            return ReadFn(d, "dpi").EndsWith("_byte") ? a[0] : (a[1] << 8) | a[2];
        }

        public static bool SetDpi(IRazerDevice d, int dpi)
        {
            return d.Exec("dpi", true, P("dpi_x", dpi, "dpi_y", dpi)) != null;
        }

        public static List<int> GetStages(IRazerDevice d, out int active)
        {
            active = 1;
            if (!d.Spec.CanRead("dpi_stages")) return null;
            var a = d.Exec("dpi_stages", false, null);
            if (a == null) return null;
            active = a[1];
            int count = Math.Min((int)a[2], 5);
            var list = new List<int>();
            for (int i = 0; i < count; i++) list.Add((a[4 + i * 7] << 8) | a[5 + i * 7]);
            if (active < 1 || active > Math.Max(1, list.Count)) active = 1;
            return list;
        }

        public static bool SetStages(IRazerDevice d, List<int> stages, int active)
        {
            var dpi = new ushort[stages.Count * 2];
            for (int i = 0; i < stages.Count; i++) { dpi[i * 2] = (ushort)stages[i]; dpi[i * 2 + 1] = (ushort)stages[i]; }
            return d.Exec("dpi_stages", true, P("count", stages.Count, "active_stage", active, "dpi", dpi)) != null;
        }

        /// <summary>A few 2011-2013 mice store DPI as one byte in an undocumented unit; RazerLite leaves those alone.</summary>
        public static bool DpiSupported(DeviceSpec s)
        {
            List<Step> w;
            return s.Write.TryGetValue("dpi", out w) && w.All(x => !x.Fn.EndsWith("_byte") && !x.Fn.Contains("orochi2011"));
        }

        public static bool PollingV2(IRazerDevice d) { return ReadFn(d, "poll_rate").EndsWith("polling_rate2"); }

        public static int[] PollRates(IRazerDevice d)
        {
            if (d.Spec.PollRates != null && d.Spec.PollRates.Length > 0) return d.Spec.PollRates;
            return PollingV2(d) ? new[] { 125, 250, 500, 1000, 2000, 4000, 8000 } : new[] { 125, 500, 1000 };
        }

        public static int GetPolling(IRazerDevice d)
        {
            if (!d.Spec.CanRead("poll_rate")) return 0;
            var a = d.Exec("poll_rate", false, null);
            if (a == null) return 0;
            if (PollingV2(d))
            {
                switch (a[1]) { case 0x01: return 8000; case 0x02: return 4000; case 0x04: return 2000; case 0x08: return 1000; case 0x10: return 500; case 0x20: return 250; case 0x40: return 125; }
                return 0;
            }
            switch (a[0]) { case 0x01: return 1000; case 0x02: return 500; case 0x08: return 125; }
            return 0;
        }

        public static bool SetPolling(IRazerDevice d, int hz)
        {
            return d.Exec("poll_rate", true, P("polling_rate", hz)) != null;
        }

        public static int GetIdle(IRazerDevice d)
        {
            if (!d.Spec.CanRead("device_idle_time")) return -1;
            var a = d.Exec("device_idle_time", false, null);
            return a == null ? -1 : (a[0] << 8) | a[1];
        }

        public static bool SetIdle(IRazerDevice d, int seconds)
        {
            return d.Exec("device_idle_time", true, P("idle_time", Math.Max(60, Math.Min(900, seconds)))) != null;
        }

        public static int GetBrightness(IRazerDevice d, LightZone z)
        {
            if (z.BrightnessAttr == null || !d.Spec.CanRead(z.BrightnessAttr)) return -1;
            var a = d.Exec(z.BrightnessAttr, false, null);
            if (a == null) return -1;
            string fn = ReadFn(d, z.BrightnessAttr);
            int raw = fn.Contains("blade") || fn.Contains("dock") ? a[1] : a[2];
            return (int)Math.Round(raw * 100.0 / 255.0);
        }

        public static bool SetBrightness(IRazerDevice d, LightZone z, int percent)
        {
            int raw = (int)Math.Round(Math.Max(0, Math.Min(100, percent)) * 255.0 / 100.0);
            return d.Exec(z.BrightnessAttr, true, P("brightness", raw)) != null;
        }

        public static bool SetEffect(IRazerDevice d, LightZone z, string effect, RazerRgb c1, RazerRgb c2, string variant, int speed, int direction)
        {
            string attr = (z.Id == "" ? "" : z.Id + "_") + "matrix_effect_" + effect;
            var p = P("rgb0", c1, "rgb1", c2, "speed", speed, "direction", direction, "state", 1);
            if (variant != null) p["variant"] = variant;
            return d.Exec(attr, true, p) != null;
        }

        static Dictionary<string, object> P(params object[] kv)
        {
            var d = new Dictionary<string, object>();
            for (int i = 0; i + 1 < kv.Length; i += 2) d[(string)kv[i]] = kv[i + 1];
            return d;
        }
    }
}
