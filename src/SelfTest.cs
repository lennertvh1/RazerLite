using System;
using System.Collections.Generic;
using System.Linq;

namespace RazerLite
{
    /// <summary>RazerLite.exe --selftest : builds every protocol step of every known device.</summary>
    internal static class SelfTest
    {
        // Features RazerLite exposes; the rest (custom frames, dongle pairing...) aren't used.
        static bool Used(string attr)
        {
            return attr == "dpi" || attr == "dpi_stages" || attr == "poll_rate" || attr == "charge_level" || attr == "charge_status"
                || attr == "device_idle_time" || attr == "firmware_version" || attr.EndsWith("brightness")
                || (attr.Contains("matrix_effect_") && !attr.EndsWith("_custom"));
        }

        public static int Run()
        {
            var p = new Dictionary<string, object>
            {
                { "dpi_x", 1600 }, { "dpi_y", 1600 }, { "count", 2 }, { "active_stage", 1 }, { "dpi", new ushort[] { 800, 800, 1600, 1600 } },
                { "polling_rate", 1000 }, { "idle_time", 300 }, { "brightness", 128 }, { "speed", 2 }, { "direction", 1 }, { "state", 1 },
                { "rgb0", new RazerRgb(1, 2, 3) }, { "rgb1", new RazerRgb(4, 5, 6) }, { "threshold", 0x26 },
            };
            int ok = 0, fail = 0, devices = 0;
            var failures = new Dictionary<string, int>();
            foreach (var spec in DeviceDb.All.Values)
            {
                devices++;
                foreach (var table in new[] { spec.Read, spec.Write })
                    foreach (var kv in table)
                    {
                        if (!Used(kv.Key) || !RazerDevice.HasBuilders(kv.Value)) continue;
                        if (kv.Key == "dpi" && !Ops.DpiSupported(spec)) continue;
                        foreach (var variant in kv.Key.EndsWith("breath") || kv.Key.EndsWith("starlight") ? new[] { "single", "dual", "random" } : new string[] { null })
                        {
                            var q = new Dictionary<string, object>(p);
                            if (variant != null) q["variant"] = variant;
                            foreach (var st in kv.Value)
                            {
                                RazerReport r = null;
                                try { r = RazerDevice.Build(st, q); } catch (Exception ex) { Console.WriteLine(ex.Message); }
                                if (r != null) ok++;
                                else
                                {
                                    fail++;
                                    string k = st.Fn + (variant != null ? "/" + variant : "");
                                    failures[k] = failures.ContainsKey(k) ? failures[k] + 1 : 1;
                                }
                            }
                        }
                    }
            }
            Console.WriteLine(devices + " devices, " + ok + " steps built, " + fail + " failed");
            foreach (var kv in failures.OrderByDescending(x => x.Value)) Console.WriteLine("  " + kv.Value + "x " + kv.Key);
            return fail == 0 ? 0 : 1;
        }
    }
}
