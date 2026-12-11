using System;
using System.Collections.Generic;

namespace RazerLite
{
    /// <summary>
    /// Fake devices for --demo: real specs from devices.json, with replies in the same byte
    /// layout real hardware uses, so Ops and the UI run exactly as they would on Windows.
    /// The recipe builders still run (Build), which also checks the device table is usable.
    /// </summary>
    internal class DemoDevice : IRazerDevice
    {
        readonly DeviceSpec _spec;
        int _dpi = 1600, _poll = 1000, _idle = 300, _active = 3, _battery = 78;
        readonly Dictionary<string, int> _bright = new Dictionary<string, int>();
        List<int> _stages = new List<int> { 400, 800, 1600, 3200 };

        DemoDevice(DeviceSpec spec) { _spec = spec; }

        public static List<IRazerDevice> Create()
        {
            var list = new List<IRazerDevice>();
            foreach (var pid in new[] { 0x00B7, 0x028D, 0x0C04 })
            {
                var s = DeviceDb.Find(pid);
                if (s != null) list.Add(new DemoDevice(s));
            }
            return list;
        }

        public string Key { get { return "DEMO" + _spec.Pid.ToString("X4"); } }
        public DeviceSpec Spec { get { return _spec; } }
        public string Connection { get { return _spec.Type == "mouse" ? "Wireless" : "USB"; } }
        public bool Broken { get { return false; } }
        public string StatusText { get { return "OK"; } }
        public bool Probe() { return true; }

        public byte[] Exec(string attr, bool write, Dictionary<string, object> p)
        {
            List<Step> steps;
            var table = write ? _spec.Write : _spec.Read;
            if (attr != "firmware_version")
            {
                if (!table.TryGetValue(attr, out steps)) return null;
                foreach (var st in steps)
                    if (RazerDevice.Build(st, p ?? new Dictionary<string, object>()) == null) throw new InvalidOperationException("demo: cannot build " + st.Fn + " for " + attr);
            }
            var a = new byte[80];
            object v;
            switch (attr)
            {
                case "firmware_version": a[0] = 1; a[1] = 4; break;
                case "charge_level": a[1] = (byte)(_battery * 255 / 100); break;
                case "charge_status": a[1] = 1; break; // show the charging look in the demo
                case "dpi":
                    if (write) { _dpi = Convert.ToInt32(p["dpi_x"]); _poll = Math.Min(_poll, 1000); }
                    a[1] = (byte)(_dpi >> 8); a[2] = (byte)_dpi; a[3] = a[1]; a[4] = a[2];
                    break;
                case "dpi_stages":
                    if (write)
                    {
                        var d = (ushort[])p["dpi"];
                        _stages = new List<int>();
                        for (int i = 0; i < d.Length / 2; i++) _stages.Add(d[i * 2]);
                        _active = Convert.ToInt32(p["active_stage"]);
                    }
                    a[1] = (byte)_active; a[2] = (byte)_stages.Count;
                    for (int i = 0; i < _stages.Count; i++) { a[3 + i * 7] = (byte)i; a[4 + i * 7] = (byte)(_stages[i] >> 8); a[5 + i * 7] = (byte)_stages[i]; }
                    break;
                case "poll_rate":
                    if (write && p.TryGetValue("polling_rate", out v)) { int hz = Convert.ToInt32(v); _poll = _spec.Type == "mouse" && hz > 1000 ? 1000 : hz; }
                    a[0] = (byte)(_poll >= 1000 ? 1 : _poll >= 500 ? 2 : 8);
                    a[1] = (byte)(_poll == 8000 ? 1 : _poll == 4000 ? 2 : _poll == 2000 ? 4 : _poll == 1000 ? 8 : _poll == 500 ? 0x10 : _poll == 250 ? 0x20 : 0x40);
                    break;
                case "device_idle_time":
                    if (write) _idle = Convert.ToInt32(p["idle_time"]);
                    a[0] = (byte)(_idle >> 8); a[1] = (byte)_idle;
                    break;
                default:
                    if (attr.EndsWith("brightness"))
                    {
                        if (write) _bright[attr] = Convert.ToInt32(p["brightness"]);
                        int b; if (!_bright.TryGetValue(attr, out b)) b = 200;
                        a[1] = (byte)b; a[2] = (byte)b;
                    }
                    break;
            }
            return a;
        }

        public void Dispose() { }
    }
}
