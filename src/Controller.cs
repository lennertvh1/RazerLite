using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Threading;
using System.Windows.Forms;

namespace RazerLite
{
    /// <summary>A single background thread that runs queued work in order.</summary>
    internal class Worker
    {
        readonly BlockingCollection<Action> _q = new BlockingCollection<Action>();

        public Worker(string name)
        {
            var t = new Thread(() =>
            {
                foreach (var a in _q.GetConsumingEnumerable())
                {
                    try { a(); } catch (Exception ex) { Log.Write(name + ": " + ex); }
                }
            }) { IsBackground = true, Name = name };
            t.Start();
        }

        public void Post(Action a) { _q.Add(a); }

        public T Call<T>(Func<T> f, int timeoutMs = 10000)
        {
            T result = default(T);
            Exception error = null;
            using (var done = new ManualResetEventSlim(false))
            {
                _q.Add(() =>
                {
                    try { result = f(); } catch (Exception ex) { error = ex; }
                    finally { done.Set(); }
                });
                if (!done.Wait(timeoutMs)) throw new TimeoutException("A device is busy, try again.");
            }
            if (error != null) throw error;
            return result;
        }
    }

    internal static class Log
    {
        static readonly object _lock = new object();
        public static void Write(string s)
        {
            try
            {
                lock (_lock)
                {
                    System.IO.Directory.CreateDirectory(Settings.Dir);
                    var path = System.IO.Path.Combine(Settings.Dir, "log.txt");
                    var fi = new System.IO.FileInfo(path);
                    if (fi.Exists && fi.Length > 512 * 1024) fi.Delete();
                    System.IO.File.AppendAllText(path, DateTime.Now.ToString("s") + " " + s + Environment.NewLine);
                }
            }
            catch { }
        }
    }

    internal class ApiResult
    {
        public bool Ok;
        public string Message;
        public ApiResult(bool ok, string msg) { Ok = ok; Message = msg; }
    }

    internal class ZoneState
    {
        public string Effect = "static", Color1 = "44D62C", Color2 = "00A8FF", Variant = "single";
        public int Speed = 2, Direction = 1, Brightness = -1;
    }

    /// <summary>One connected device and what we last read from it.</summary>
    internal class Slot
    {
        public IRazerDevice Dev;
        public bool Responsive;
        public string Firmware;
        public int Battery = -1, Charging = -1, Dpi, Active = 1, Polling, Idle = -1;
        public List<int> Stages = new List<int>();
        public List<LightZone> Zones;
        public Dictionary<string, ZoneState> ZoneStates = new Dictionary<string, ZoneState>();
        public DateTime LastLive = DateTime.MinValue;

        public DeviceSpec Spec { get { return Dev.Spec; } }
        public bool IsMouse { get { return Spec.Type == "mouse"; } }
        public bool Ready { get { return Responsive && !Dev.Broken; } }
    }

    /// <summary>
    /// Owns all devices. Device I/O runs on the Dev worker; the hook thread only reads
    /// immutable snapshots and posts work, so the cursor never waits on USB.
    /// </summary>
    internal class Controller
    {
        public const int MinDpi = 100;
        static readonly CultureInfo Inv = CultureInfo.InvariantCulture;

        public readonly Worker Dev = new Worker("device");
        readonly Worker _input = new Worker("input");
        readonly Settings _cfg;
        readonly bool _demo;
        System.Threading.Timer _timer;
        int _tickQueued, _tick;

        List<Slot> _slots = new List<Slot>();
        List<IOtherDevice> _others = new List<IOtherDevice>();
        DateTime _othersLive = DateTime.MinValue;
        List<string> _unsupported = new List<string>();
        string _error;
        string _lastPathSet = "";

        volatile Dictionary<MouseBtn, ActionKind> _acts = new Dictionary<MouseBtn, ActionKind>();
        volatile Dictionary<MouseBtn, KeyCombo> _combos = new Dictionary<MouseBtn, KeyCombo>();
        volatile int _sniperDpi;
        int _sniperRestore = -1;

        public Action<string> Flash = s => { };
        public Func<bool> HookActive = () => false;
        public Func<bool> GetAutostart = () => false;
        public Action<bool> SetAutostart = b => { };
        public Action<string> TrayText = s => { };
        public Updater Updater;

        public Controller(Settings cfg, bool demo)
        {
            _cfg = cfg;
            _demo = demo;
            LoadButtons();
        }

        public void Start()
        {
            Dev.Post(Discover);
            _timer = new System.Threading.Timer(_ =>
            {
                if (Interlocked.Exchange(ref _tickQueued, 1) == 1) return;
                Dev.Post(() => { try { Tick(); } finally { Interlocked.Exchange(ref _tickQueued, 0); } });
            }, null, 3000, 3000);
        }

        // ------------------------------------------------------------ discovery
        void Discover()
        {
            foreach (var s in _slots) s.Dev.Dispose();
            foreach (var o in _others) o.Dispose();
            _slots = new List<Slot>();
            _others = new List<IOtherDevice>();
            try
            {
                List<IRazerDevice> devs;
                if (_demo) { devs = DemoDevice.Create(); _unsupported = new List<string> { "Razer Kraken V3 · Kraken headsets use a different protocol that RazerLite does not speak yet." }; }
                else devs = RazerDevice.Discover(out _unsupported);
                // The same mouse can show up twice (cable + dongle). Keep the one that answers, prefer wired.
                foreach (var g in devs.GroupBy(d => d.Spec.Name))
                {
                    var ordered = g.Select(d => new { d, ok = d.Probe() }).OrderByDescending(x => x.ok).ThenBy(x => x.d.Connection == "Wired" ? 0 : x.d.Connection.EndsWith("Bluetooth") ? 2 : 1).ToList();
                    var keep = ordered[0];
                    foreach (var x in ordered.Skip(1)) x.d.Dispose();
                    var slot = new Slot { Dev = keep.d, Responsive = keep.ok, Zones = Lighting.Zones(keep.d.Spec) };
                    LoadZoneStates(slot);
                    _slots.Add(slot);
                    if (slot.Responsive) OnConnected(slot);
                }
                _slots = _slots.OrderBy(s => TypeOrder(s.Spec.Type)).ThenBy(s => s.Spec.Name).ToList();
                try { _others = _demo ? OtherDevices.Demo() : OtherDevices.Discover(_unsupported); }
                catch (Exception ex) { Log.Write("other devices: " + ex.Message); }
                foreach (var o in _others) { try { o.Refresh(); } catch (Exception ex) { Log.Write(o.Name + ": " + ex.Message); } }
                _error = null;
                Log.Write("devices: " + string.Join(", ", _slots.Select(s => s.Spec.Name + " " + s.Spec.Pid.ToString("X4") + (s.Responsive ? "" : " (asleep)"))
                    .Concat(_others.Select(o => o.Name + " " + o.Pid.ToString("X4") + (o.Responsive ? "" : " (not responding)"))).ToArray()));
            }
            catch (Exception ex)
            {
                _error = "Device scan failed: " + ex.Message;
                Log.Write(_error + " " + ex);
            }
            _lastPathSet = PathSet();
            UpdateTray();
        }

        static int TypeOrder(string t) { return t == "mouse" ? 0 : t == "keyboard" ? 1 : t == "mousemat" ? 2 : 3; }

        string PathSet()
        {
            if (_demo) return "demo";
            try { return string.Join("|", HidEnumerator.List(RazerDevice.VID).Select(i => i.Path).Concat(OtherDevices.Paths()).OrderBy(p => p).ToArray()); }
            catch { return ""; }
        }

        void OnConnected(Slot s)
        {
            if (_cfg.GetBool("opt.reapply", true)) Reapply(s);
            RefreshAll(s);
        }

        void Reapply(Slot s)
        {
            string k = "dev." + s.Spec.Pid.ToString("X4");
            int d = _cfg.GetInt(k + ".dpi", 0);
            if (d >= MinDpi && Ops.DpiSupported(s.Spec)) Ops.SetDpi(s.Dev, d);
            int p = _cfg.GetInt(k + ".poll", 0);
            if (p > 0 && s.Spec.CanWrite("poll_rate")) Ops.SetPolling(s.Dev, p);
            foreach (var z in s.Zones)
            {
                if (!_cfg.GetBool(k + ".zone." + z.Id + ".set", false)) continue;
                var zs = s.ZoneStates[z.Id];
                if (zs.Brightness >= 0 && z.BrightnessAttr != null) Ops.SetBrightness(s.Dev, z, zs.Brightness);
                if (z.Effects.Contains(zs.Effect)) ApplyEffect(s, z, zs);
            }
        }

        void RefreshAll(Slot s)
        {
            if (!s.Ready) return;
            s.Firmware = Ops.Firmware(s.Dev);
            RefreshBattery(s);
            RefreshLive(s, true);
            s.Polling = Ops.GetPolling(s.Dev);
            s.Idle = Ops.GetIdle(s.Dev);
            foreach (var z in s.Zones)
            {
                int b = Ops.GetBrightness(s.Dev, z);
                if (b >= 0) s.ZoneStates[z.Id].Brightness = b;
            }
        }

        void RefreshBattery(Slot s)
        {
            if (!s.Ready) return;
            s.Battery = Ops.Battery(s.Dev);
            s.Charging = Ops.Charging(s.Dev);
        }

        /// <summary>DPI and the active stage can change on the device itself (its DPI button), so re-read them while the UI is watching.</summary>
        void RefreshLive(Slot s, bool force = false)
        {
            if (!s.Ready || (!force && (DateTime.UtcNow - s.LastLive).TotalMilliseconds < 1500)) return;
            s.LastLive = DateTime.UtcNow;
            if (s.Spec.CanRead("dpi")) { int d = Ops.GetDpi(s.Dev); if (d > 0) s.Dpi = d; }
            int a;
            var st = Ops.GetStages(s.Dev, out a);
            if (st != null) { s.Stages = st; s.Active = a; }
        }

        void Tick()
        {
            _tick++;
            if (_tick % 2 == 0)
            {
                var ps = PathSet();
                if (ps != _lastPathSet || _slots.Any(s => s.Dev.Broken) || _others.Any(o => o.Broken)) { Discover(); return; }
            }
            // Headsets: every 3 s while off (so turning one on shows up right away), every ~15 s once connected.
            foreach (var o in _others.Where(o => o.Type == "headset" && (!o.Responsive || _tick % 5 == 0)))
            {
                bool was = o.Responsive;
                try { o.Refresh(); } catch (Exception ex) { Log.Write(o.Name + ": " + ex.Message); }
                if (o.Responsive != was) { Log.Write(o.Name + (o.Responsive ? " connected" : " disconnected")); UpdateTray(); }
            }
            foreach (var s in _slots)
            {
                if (!s.Responsive)
                {
                    if (s.Dev.Probe()) { s.Responsive = true; OnConnected(s); UpdateTray(); }
                    continue;
                }
                if (_tick % 20 == 0) RefreshBattery(s); // about once a minute
            }
            if (_tick % 20 == 0) UpdateTray();
        }

        void UpdateTray()
        {
            var m = _slots.FirstOrDefault(s => s.Ready && s.Battery >= 0);
            if (m != null) TrayText("RazerLite · " + m.Spec.Name + " · " + m.Battery + "%" + (m.Charging == 1 ? " charging" : ""));
            else
            {
                int n = _slots.Count + _others.Count;
                TrayText(n == 0 ? "RazerLite · no devices" : "RazerLite · " + n + " device" + (n == 1 ? "" : "s"));
            }
        }

        Slot Find(Dictionary<string, object> body)
        {
            object k;
            if (!body.TryGetValue("device", out k)) return null;
            return _slots.FirstOrDefault(s => s.Dev.Key == Convert.ToString(k));
        }

        Slot PrimaryMouse
        {
            get { return _slots.FirstOrDefault(s => s.Ready && s.IsMouse && Ops.DpiSupported(s.Spec)); }
        }

        // ------------------------------------------------------------ lighting state (persisted per PID)
        void LoadZoneStates(Slot s)
        {
            string k = "dev." + s.Spec.Pid.ToString("X4") + ".zone.";
            foreach (var z in s.Zones)
            {
                var zs = new ZoneState();
                string p = k + z.Id + ".";
                zs.Effect = _cfg.Get(p + "effect", z.Effects.Contains("static") ? "static" : z.Effects.FirstOrDefault() ?? "static");
                zs.Color1 = _cfg.Get(p + "c1", zs.Color1);
                zs.Color2 = _cfg.Get(p + "c2", zs.Color2);
                zs.Variant = _cfg.Get(p + "variant", zs.Variant);
                zs.Speed = _cfg.GetInt(p + "speed", zs.Speed);
                zs.Direction = _cfg.GetInt(p + "dir", zs.Direction);
                zs.Brightness = _cfg.GetInt(p + "bright", -1);
                s.ZoneStates[z.Id] = zs;
            }
        }

        void SaveZoneState(Slot s, LightZone z)
        {
            var zs = s.ZoneStates[z.Id];
            string p = "dev." + s.Spec.Pid.ToString("X4") + ".zone." + z.Id + ".";
            _cfg.Set(p + "set", true);
            _cfg.Set(p + "effect", zs.Effect); _cfg.Set(p + "c1", zs.Color1); _cfg.Set(p + "c2", zs.Color2);
            _cfg.Set(p + "variant", zs.Variant); _cfg.Set(p + "speed", zs.Speed); _cfg.Set(p + "dir", zs.Direction);
            if (zs.Brightness >= 0) _cfg.Set(p + "bright", zs.Brightness);
            _cfg.Save();
        }

        bool ApplyEffect(Slot s, LightZone z, ZoneState zs)
        {
            int[] dirs = s.Spec.WaveDirs ?? new[] { 1, 2 };
            int dir = zs.Direction == 2 ? dirs[dirs.Length - 1] : dirs[0];
            string variant = zs.Effect == "breath" || zs.Effect == "starlight" ? zs.Variant : null;
            return Ops.SetEffect(s.Dev, z, zs.Effect, RazerRgb.Parse(zs.Color1), RazerRgb.Parse(zs.Color2), variant, zs.Speed, dir);
        }

        // ------------------------------------------------------------ state for the UI (Dev thread)
        public Dictionary<string, object> State()
        {
            foreach (var s in _slots) RefreshLive(s);
            // While the window is open, keep the headset in sync with its own buttons (EQ, mute, lighting).
            if ((DateTime.UtcNow - _othersLive).TotalMilliseconds > 1800)
            {
                _othersLive = DateTime.UtcNow;
                foreach (var o in _others.Where(o => o.Type == "headset" && o.Responsive)) { try { o.Refresh(); } catch (Exception ex) { Log.Write(o.Name + ": " + ex.Message); } }
            }
            var devices = new List<object>();
            foreach (var s in _slots)
            {
                var spec = s.Spec;
                var zones = new List<object>();
                foreach (var z in s.Zones)
                {
                    var zs = s.ZoneStates[z.Id];
                    zones.Add(new Dictionary<string, object>
                    {
                        { "id", z.Id }, { "label", z.Label }, { "effects", z.Effects }, { "hasBrightness", z.BrightnessAttr != null },
                        { "brightness", zs.Brightness }, { "effect", zs.Effect }, { "color1", zs.Color1 }, { "color2", zs.Color2 },
                        { "variant", zs.Variant }, { "speed", zs.Speed }, { "direction", zs.Direction },
                    });
                }
                devices.Add(new Dictionary<string, object>
                {
                    { "key", s.Dev.Key }, { "name", spec.Name }, { "type", spec.Type }, { "connection", s.Dev.Connection },
                    { "pid", spec.Pid.ToString("X4") }, { "responsive", s.Ready }, { "firmware", s.Firmware },
                    { "battery", s.Battery }, { "charging", s.Charging == 1 },
                    { "caps", new Dictionary<string, object>
                        {
                            { "dpi", Ops.DpiSupported(spec) }, { "dpiMax", spec.DpiMax > 0 ? spec.DpiMax : 30000 },
                            { "stages", spec.CanRead("dpi_stages") && spec.CanWrite("dpi_stages") },
                            { "polling", spec.CanWrite("poll_rate") }, { "pollRates", Ops.PollRates(s.Dev) },
                            { "idle", spec.CanWrite("device_idle_time") }, { "battery", spec.CanRead("charge_level") },
                        } },
                    { "dpi", s.Dpi }, { "stages", s.Stages }, { "activeStage", s.Active }, { "polling", s.Polling },
                    { "idleSeconds", s.Idle }, { "zones", zones },
                });
            }

            foreach (var o in _others)
            {
                var j = new Dictionary<string, object>
                {
                    { "key", o.Key }, { "name", o.Name }, { "brand", o.Brand }, { "type", o.Type }, { "connection", o.Connection },
                    { "pid", o.Pid.ToString("X4") }, { "vid", o.Vid.ToString("X4") }, { "responsive", o.Responsive }, { "firmware", o.Firmware },
                    { "battery", o.Battery }, { "charging", false },
                    { "caps", new Dictionary<string, object>
                        {
                            { "dpi", false }, { "dpiMax", 0 }, { "stages", false }, { "polling", false }, { "pollRates", new int[0] },
                            { "idle", false }, { "battery", o.Type == "headset" },
                        } },
                    { "dpi", 0 }, { "stages", new int[0] }, { "activeStage", 1 }, { "polling", 0 }, { "idleSeconds", -1 }, { "zones", new object[0] },
                };
                o.Fill(j);
                devices.Add(j);
            }

            var btns = new Dictionary<string, object>();
            var acts = _acts; var combos = _combos;
            foreach (MouseBtn b in Enum.GetValues(typeof(MouseBtn)))
            {
                ActionKind k; KeyCombo c;
                acts.TryGetValue(b, out k);
                combos.TryGetValue(b, out c);
                btns[b.ToString()] = new Dictionary<string, object> { { "action", k.ToString() }, { "keys", c == null ? "" : c.ToString() } };
            }
            var st = new Dictionary<string, object>
            {
                { "version", Program.Version }, { "demo", _demo }, { "error", _error },
                { "devices", devices }, { "unsupported", _unsupported },
                { "buttons", btns }, { "sniperDpi", _sniperDpi },
                { "autostart", GetAutostart() }, { "reapply", _cfg.GetBool("opt.reapply", true) },
                { "autoUpdate", _cfg.GetBool("opt.autoupdate", true) }, { "devChannel", _cfg.GetBool("opt.devchannel", false) },
                { "hookActive", HookActive() },
            };
            if (Updater != null) st["update"] = Updater.StateJson();
            return st;
        }

        // ------------------------------------------------------------ API (Dev thread)
        public ApiResult Handle(string path, Dictionary<string, object> body)
        {
            object dk;
            if (body.TryGetValue("device", out dk))
            {
                var other = _others.FirstOrDefault(o => o.Key == Convert.ToString(dk));
                if (other != null) return other.Handle(path, body);
            }
            switch (path)
            {
                case "/api/reconnect":
                    Discover();
                    {
                        int n = _slots.Count + _others.Count;
                        return n > 0 ? new ApiResult(true, "Found " + n + " device" + (n == 1 ? "" : "s") + ".") : new ApiResult(false, "No supported devices found.");
                    }
                case "/api/options":
                    if (body.ContainsKey("autostart")) SetAutostart(ToBool(body["autostart"]));
                    if (body.ContainsKey("reapply")) _cfg.Set("opt.reapply", ToBool(body["reapply"]));
                    if (body.ContainsKey("autoUpdate")) _cfg.Set("opt.autoupdate", ToBool(body["autoUpdate"]));
                    if (body.ContainsKey("devChannel"))
                    {
                        bool on = ToBool(body["devChannel"]);
                        _cfg.Set("opt.devchannel", on);
                        _cfg.Save();
                        if (Updater != null) ThreadPool.QueueUserWorkItem(_ => Updater.CheckNow());
                        return new ApiResult(true, on ? "Development builds on. Checking for the newest one…" : "Back on stable releases. Checking…");
                    }
                    _cfg.Save();
                    return new ApiResult(true, "Saved.");
                case "/api/buttons":
                    return SaveButtons(body);
                case "/api/update/check":
                    if (Updater == null) return new ApiResult(false, "Updates aren't available.");
                    Updater.CheckNow();
                    return Updater.Available ? new ApiResult(true, "Version " + Updater.LatestVersion + " is available.") : new ApiResult(Updater.Error == null, Updater.Error ?? "You're on the latest version.");
                case "/api/update/install":
                    if (Updater == null || !Updater.Available) return new ApiResult(false, "No update to install.");
                    string err = Updater.Install();
                    return err == null ? new ApiResult(true, "Installing " + Updater.LatestVersion + "… RazerLite restarts in a moment.") : new ApiResult(false, err);
            }

            var s = Find(body);
            if (s == null) return new ApiResult(false, "That device isn't connected anymore.");
            if (!s.Ready) return new ApiResult(false, s.Spec.Name + " isn't responding.");
            var dev = s.Dev;
            string pidKey = "dev." + s.Spec.Pid.ToString("X4");
            switch (path)
            {
                case "/api/dpi":
                {
                    int v = ClampDpi(s, ToInt(body, "dpi"));
                    if (!Ops.SetDpi(dev, v)) return Fail(s, "Couldn't set DPI");
                    int d = Ops.GetDpi(dev); s.Dpi = d > 0 ? d : v;
                    _cfg.Set(pidKey + ".dpi", s.Dpi); _cfg.Save();
                    return new ApiResult(true, "DPI set to " + s.Dpi.ToString("N0", Inv) + ".");
                }
                case "/api/stages":
                {
                    var list = new List<int>();
                    var raw = body.ContainsKey("stages") ? body["stages"] as System.Collections.ArrayList : null;
                    if (raw != null) foreach (var o in raw) list.Add(ClampDpi(s, Convert.ToInt32(o)));
                    if (list.Count == 0 || list.Count > 5) return new ApiResult(false, "Use 1 to 5 stages.");
                    int active = Math.Max(1, Math.Min(list.Count, ToInt(body, "active")));
                    if (!Ops.SetStages(dev, list, active)) return Fail(s, "Couldn't save the stages");
                    Ops.SetDpi(dev, list[active - 1]);
                    _cfg.Set(pidKey + ".dpi", list[active - 1]); _cfg.Save();
                    RefreshLive(s, true);
                    if (body.ContainsKey("activateOnly")) return new ApiResult(true, "Stage " + active + " is active (" + list[active - 1].ToString("N0", Inv) + " DPI).");
                    return new ApiResult(true, list.Count + " DPI stages saved to the " + s.Spec.Type + ".");
                }
                case "/api/polling":
                {
                    int hz = ToInt(body, "hz");
                    Ops.SetPolling(dev, hz);
                    Thread.Sleep(120);
                    s.Polling = Ops.GetPolling(dev);
                    if (s.Polling == hz || s.Polling == 0 && !s.Spec.CanRead("poll_rate"))
                    {
                        _cfg.Set(pidKey + ".poll", hz); _cfg.Save();
                        return new ApiResult(true, "Polling rate is now " + hz.ToString("N0", Inv) + " Hz.");
                    }
                    return new ApiResult(false, "The device stayed at " + (s.Polling > 0 ? s.Polling.ToString("N0", Inv) + " Hz" : "an unknown rate") + ". " + hz.ToString("N0", Inv) + " Hz isn't available on this connection.");
                }
                case "/api/idle":
                {
                    int sec = Math.Max(60, Math.Min(900, ToInt(body, "seconds")));
                    if (!Ops.SetIdle(dev, sec)) return Fail(s, "Couldn't set the sleep timer");
                    s.Idle = Ops.GetIdle(dev);
                    return new ApiResult(true, s.Spec.Name + " sleeps after " + (sec / 60) + " min of inactivity.");
                }
                case "/api/lighting":
                {
                    string zid = body.ContainsKey("zone") ? Convert.ToString(body["zone"]) : "";
                    var z = s.Zones.FirstOrDefault(x => x.Id == zid);
                    if (z == null) return new ApiResult(false, "Unknown lighting zone.");
                    var zs = s.ZoneStates[z.Id];
                    if (body.ContainsKey("brightness") && z.BrightnessAttr != null)
                    {
                        int b = Math.Max(0, Math.Min(100, ToInt(body, "brightness")));
                        if (!Ops.SetBrightness(dev, z, b)) return Fail(s, "Couldn't set the brightness");
                        zs.Brightness = b;
                        SaveZoneState(s, z);
                        if (!body.ContainsKey("effect")) return new ApiResult(true, z.Label + " brightness " + b + "%.");
                    }
                    if (body.ContainsKey("effect"))
                    {
                        string e = Convert.ToString(body["effect"]);
                        if (!z.Effects.Contains(e)) return new ApiResult(false, "That effect isn't available here.");
                        zs.Effect = e;
                        if (body.ContainsKey("color1")) zs.Color1 = Hex(body["color1"], zs.Color1);
                        if (body.ContainsKey("color2")) zs.Color2 = Hex(body["color2"], zs.Color2);
                        if (body.ContainsKey("variant")) { var v = Convert.ToString(body["variant"]); if (v == "single" || v == "dual" || v == "random") zs.Variant = v; }
                        if (body.ContainsKey("speed")) zs.Speed = Math.Max(1, Math.Min(4, ToInt(body, "speed")));
                        if (body.ContainsKey("direction")) zs.Direction = ToInt(body, "direction") == 2 ? 2 : 1;
                        if (!ApplyEffect(s, z, zs)) return Fail(s, "Couldn't set the effect");
                        SaveZoneState(s, z);
                        return new ApiResult(true, z.Label + ": " + EffectLabel(e) + ".");
                    }
                    return new ApiResult(true, "Saved.");
                }
            }
            return new ApiResult(false, "Unknown request.");
        }

        static string EffectLabel(string e)
        {
            switch (e) { case "none": return "off"; case "breath": return "breathing"; default: return e; }
        }

        static string Hex(object o, string fallback)
        {
            var s = Convert.ToString(o).TrimStart('#');
            return s.Length == 6 && s.All(Uri.IsHexDigit) ? s.ToUpperInvariant() : fallback;
        }

        ApiResult Fail(Slot s, string what) { return new ApiResult(false, what + ": " + s.Dev.StatusText + "."); }

        static int ClampDpi(Slot s, int v) { return Math.Max(MinDpi, Math.Min(s.Spec.DpiMax > 0 ? s.Spec.DpiMax : 30000, v)); }
        static int ClampAny(int v) { return Math.Max(MinDpi, Math.Min(50000, v)); }
        static bool ToBool(object o) { return o is bool ? (bool)o : Convert.ToBoolean(o); }
        static int ToInt(Dictionary<string, object> b, string k) { object o; return b.TryGetValue(k, out o) && o != null ? Convert.ToInt32(o) : 0; }

        // ------------------------------------------------------------ buttons
        void LoadButtons()
        {
            var a = new Dictionary<MouseBtn, ActionKind>();
            var c = new Dictionary<MouseBtn, KeyCombo>();
            foreach (MouseBtn b in Enum.GetValues(typeof(MouseBtn)))
            {
                a[b] = ParseAction(_cfg.Get("btn." + b, "Default"));
                c[b] = KeyCombo.Parse(_cfg.Get("btn." + b + ".keys", ""));
            }
            _acts = a; _combos = c;
            _sniperDpi = ClampAny(_cfg.GetInt("sniper.dpi", 400));
        }

        ApiResult SaveButtons(Dictionary<string, object> body)
        {
            var map = body.ContainsKey("buttons") ? body["buttons"] as Dictionary<string, object> : null;
            if (map != null)
                foreach (MouseBtn b in Enum.GetValues(typeof(MouseBtn)))
                {
                    if (!map.ContainsKey(b.ToString())) continue;
                    var e = map[b.ToString()] as Dictionary<string, object>;
                    if (e == null) continue;
                    ActionKind k = ParseAction(e.ContainsKey("action") ? Convert.ToString(e["action"]) : "");
                    string keys = e.ContainsKey("keys") ? Convert.ToString(e["keys"]) : "";
                    if (k == ActionKind.KeyCombo && KeyCombo.Parse(keys).Key == Keys.None)
                        return new ApiResult(false, "Press a key combination for " + Label(b) + " first.");
                    _cfg.Set("btn." + b, k.ToString());
                    _cfg.Set("btn." + b + ".keys", KeyCombo.Parse(keys).ToString());
                }
            if (body.ContainsKey("sniperDpi")) _cfg.Set("sniper.dpi", ClampAny(ToInt(body, "sniperDpi")));
            _cfg.Save();
            LoadButtons();
            return new ApiResult(true, "Button mapping saved.");
        }

        static ActionKind ParseAction(string s)
        {
            ActionKind k;
            return Enum.TryParse(s, false, out k) && Enum.IsDefined(typeof(ActionKind), k) && !char.IsDigit((s ?? "0")[0]) ? k : ActionKind.Default;
        }

        static string Label(MouseBtn b)
        {
            switch (b) { case MouseBtn.Back: return "the back side button"; case MouseBtn.Forward: return "the front side button"; default: return "the wheel click"; }
        }

        /// <summary>Runs on the hook thread: decide instantly, do the work elsewhere.</summary>
        public bool OnHook(MouseBtn b, bool down)
        {
            ActionKind k;
            if (!_acts.TryGetValue(b, out k) || k == ActionKind.Default) return false;
            if (k == ActionKind.Disabled) return true;
            KeyCombo combo;
            _combos.TryGetValue(b, out combo);
            if (k == ActionKind.KeyCombo && (combo == null || combo.Key == Keys.None)) return false;

            switch (k)
            {
                case ActionKind.DpiCycle: if (down) Dev.Post(() => DpiStep(1, true)); break;
                case ActionKind.DpiUp: if (down) Dev.Post(() => DpiStep(1, false)); break;
                case ActionKind.DpiDown: if (down) Dev.Post(() => DpiStep(-1, false)); break;
                case ActionKind.Sniper: Dev.Post(() => Sniper(down)); break;
                default: _input.Post(() => RunInput(k, combo, down)); break;
            }
            return true;
        }

        static void RunInput(ActionKind k, KeyCombo combo, bool down)
        {
            switch (k)
            {
                case ActionKind.KeyCombo: InputSender.Combo(combo, down); return;
                case ActionKind.LeftClick: InputSender.Mouse(down ? InputSender.LEFTDOWN : InputSender.LEFTUP); return;
                case ActionKind.RightClick: InputSender.Mouse(down ? InputSender.RIGHTDOWN : InputSender.RIGHTUP); return;
                case ActionKind.MiddleClick: InputSender.Mouse(down ? InputSender.MIDDLEDOWN : InputSender.MIDDLEUP); return;
            }
            if (!down) return;
            switch (k)
            {
                case ActionKind.DoubleClick:
                    InputSender.Mouse(InputSender.LEFTDOWN); InputSender.Mouse(InputSender.LEFTUP);
                    InputSender.Mouse(InputSender.LEFTDOWN); InputSender.Mouse(InputSender.LEFTUP); break;
                case ActionKind.BrowserBack: InputSender.KeyTap(Keys.BrowserBack); break;
                case ActionKind.BrowserForward: InputSender.KeyTap(Keys.BrowserForward); break;
                case ActionKind.PlayPause: InputSender.KeyTap(Keys.MediaPlayPause); break;
                case ActionKind.NextTrack: InputSender.KeyTap(Keys.MediaNextTrack); break;
                case ActionKind.PrevTrack: InputSender.KeyTap(Keys.MediaPreviousTrack); break;
                case ActionKind.VolumeUp: InputSender.KeyTap(Keys.VolumeUp); break;
                case ActionKind.VolumeDown: InputSender.KeyTap(Keys.VolumeDown); break;
                case ActionKind.Mute: InputSender.KeyTap(Keys.VolumeMute); break;
            }
        }

        public void DpiStep(int delta, bool wrap)
        {
            var s = PrimaryMouse;
            if (s == null) return;
            int active;
            var st = Ops.GetStages(s.Dev, out active);
            if (st == null || st.Count == 0) { Flash("No DPI stages"); return; }
            int n = st.Count, i = active - 1 + delta;
            i = wrap ? ((i % n) + n) % n : Math.Max(0, Math.Min(n - 1, i));
            Ops.SetStages(s.Dev, st, i + 1);
            Ops.SetDpi(s.Dev, st[i]);
            s.Stages = st; s.Active = i + 1; s.Dpi = st[i];
            _cfg.Set("dev." + s.Spec.Pid.ToString("X4") + ".dpi", s.Dpi); _cfg.Save();
            Flash(s.Dpi.ToString("N0", Inv) + " DPI  ·  " + (i + 1) + "/" + n);
        }

        void Sniper(bool down)
        {
            var s = PrimaryMouse;
            if (s == null) return;
            if (down)
            {
                if (_sniperRestore > 0) return;
                _sniperRestore = s.Dpi > 0 ? s.Dpi : 800;
                Ops.SetDpi(s.Dev, _sniperDpi);
                Flash("Sniper  ·  " + _sniperDpi.ToString("N0", Inv) + " DPI");
            }
            else if (_sniperRestore > 0)
            {
                Ops.SetDpi(s.Dev, _sniperRestore);
                Flash(_sniperRestore.ToString("N0", Inv) + " DPI");
                _sniperRestore = -1;
            }
        }

        public void Shutdown()
        {
            if (_timer != null) _timer.Dispose();
            try { Dev.Call(() => { foreach (var s in _slots) s.Dev.Dispose(); foreach (var o in _others) o.Dispose(); return 0; }, 2000); } catch { }
        }
    }
}
