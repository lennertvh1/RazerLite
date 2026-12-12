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
            fail += OthersTest();
            return fail == 0 ? 0 : 1;
        }

        /// <summary>Talks VIA and the Scape protocol to the simulated devices, and loads every VIA definition.</summary>
        static int OthersTest()
        {
            var errors = new List<string>();
            Action<bool, string> check = (c, m) => { if (!c) errors.Add(m); };
            int defs = ViaDef.All.Count, lit = ViaDef.All.Values.Count(d => d.Controls.Any(c => c.Name == "id_qmk_rgb_matrix_effect"));
            check(defs >= 100 && lit >= 90, "VIA definitions: " + defs + "/" + lit);
            var devs = OtherDevices.Demo();
            var kb = devs.OfType<ViaKeyboard>().FirstOrDefault();
            var hs = devs.OfType<ScapeHeadset>().FirstOrDefault();
            check(kb != null && hs != null, "demo devices missing");
            if (kb != null)
            {
                kb.Refresh();
                check(kb.Layers == DemoVia.DemoLayers && kb.Keymap.Length == kb.Layers * 6 * 21 && kb.Keymap[21 + 1] == 0x1E, "keymap read");
                check(kb.Macros.Count == 16 && System.Text.Encoding.ASCII.GetString(kb.Macros[0]) == "Hello from RazerLite!", "macros read");
                check(kb.Debounce != null && kb.Nkro == true && kb.Rate != null && kb.Lpm != null, "Keychron settings read");
                check(kb.Handle("/api/via-key", new Dictionary<string, object> { { "layer", 2 }, { "row", 3 }, { "col", 1 }, { "code", 0x29 } }).Ok, "set key");
                check(kb.Handle("/api/via-macros", new Dictionary<string, object> { { "macros", new System.Collections.ArrayList { new System.Collections.ArrayList { 97, 98, 99 } } } }).Ok, "set macros");
                check(kb.Handle("/api/via-keychron", new Dictionary<string, object> { { "setting", "debounce" }, { "value", new Dictionary<string, object> { { "type", 0 }, { "time", 8 } } } }).Ok, "set debounce");
                kb.LoadAll();
                var js = new Dictionary<string, object>();
                kb.Fill(js);
                string json = new System.Web.Script.Serialization.JavaScriptSerializer { MaxJsonLength = int.MaxValue }.Serialize(js);
                check(json.Contains("\"keymap\":[") && json.Contains("\"keys\":[[") && json.Contains("\"debounce\":{"), "keyboard JSON");
                check(kb.Keymap[(2 * 6 + 3) * 21 + 1] == 0x29 && System.Text.Encoding.ASCII.GetString(kb.Macros[0]) == "abc" && kb.Macros[1].Length == 0 && kb.Debounce[1] == 8, "keymap/macros/debounce round trip");
                check(kb.Responsive, "keyboard not responding");
                var r1 = kb.Handle("/api/via", new Dictionary<string, object> { { "name", "id_qmk_rgb_matrix_color" }, { "value", new System.Collections.ArrayList { 10, 200 } } });
                var r2 = kb.Handle("/api/via", new Dictionary<string, object> { { "name", "id_qmk_rgb_matrix_brightness" }, { "value", 77 }, { "save", false } });
                check(r1.Ok && r2.Ok, "VIA set failed");
                kb.Refresh();
                var j = new Dictionary<string, object>();
                kb.Fill(j);
                var cs = (List<object>)((Dictionary<string, object>)j["via"])["controls"];
                Func<string, object> val = n => ((Dictionary<string, object>)cs.First(c => (string)((Dictionary<string, object>)c)["name"] == n))["value"];
                check(Convert.ToInt32(val("id_qmk_rgb_matrix_brightness")) == 77, "VIA brightness round trip");
                var col = (int[])val("id_qmk_rgb_matrix_color");
                check(col[0] == 10 && col[1] == 200, "VIA colour round trip");
            }
            if (hs != null)
            {
                hs.Refresh();
                check(hs.Responsive && hs.Battery == 82 && hs.Firmware == "1.2.7", "Scape state");
                check(ScapeHeadset.LevelFromCode(55) == 10 && ScapeHeadset.CodeFromLevel(100) == 100 && ScapeHeadset.CodeFromLevel(0) == 0, "sidetone codes");
                check(hs.Handle("/api/headset", new Dictionary<string, object> { { "setting", "sidetone" }, { "value", 70 } }).Ok && ScapeHeadset.LevelFromCode(hs.SidetoneCode) == 70, "sidetone up");
                check(hs.Handle("/api/headset", new Dictionary<string, object> { { "setting", "sidetone" }, { "value", 0 } }).Ok && hs.SidetoneCode == 0, "sidetone off");
                check(hs.Handle("/api/headset", new Dictionary<string, object> { { "setting", "eq" }, { "value", 2 } }).Ok, "eq");
                hs.Refresh();
                check(hs.EqSlot == 2, "eq round trip");
                check(hs.Eq.Count == 3 && hs.Eq[0].Name == "Balance" && hs.Eq[1].Name == "Clarity" && hs.Eq[0].Bands.Count == 3, "EQ presets read");
                var mine = new System.Collections.ArrayList
                {
                    new Dictionary<string, object> { { "type", 0 }, { "freq", 1000 }, { "gain", 5.5 }, { "q", 1.4 } },
                    new Dictionary<string, object> { { "type", 4 }, { "freq", 40 }, { "gain", 0 }, { "q", 0.7 } },
                };
                var save = hs.Handle("/api/headset", new Dictionary<string, object> { { "setting", "eqBands" }, { "value", new Dictionary<string, object> { { "slot", 2 }, { "name", "Mine" }, { "bands", mine }, { "save", true } } } });
                hs.Eq.Clear();
                hs.Refresh();
                check(save.Ok && hs.Eq[1].Name == "Mine" && hs.Eq[1].Bands.Count == 2 && hs.Eq[1].Bands[0].Gain == 5.5 && hs.Eq[1].Bands[1].Type == 4, "EQ save round trip");
                var flat = Biquad.Coefs(new EqBand { Type = 0, Freq = 1000, Gain = 0, Q = 0.7 }, 48000);
                check(Math.Abs(flat[0] - 1) < 1e-9 && Math.Abs(flat[1] - flat[3]) < 1e-9, "flat biquad");
            }
            Console.WriteLine("Keychron/Fractal: " + defs + " VIA definitions, " + (errors.Count == 0 ? "protocol OK" : string.Join("; ", errors.ToArray())));
            return errors.Count;
        }
    }
}
