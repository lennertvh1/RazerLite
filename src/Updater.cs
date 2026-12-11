using System;
using System.Collections;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Net;
using System.Security.Cryptography;
using System.Threading;
using System.Web.Script.Serialization;

namespace RazerLite
{
    /// <summary>
    /// Checks GitHub Releases for a newer RazerLite.exe and swaps it in.
    /// Windows lets a running exe be renamed, so: download next to it, verify the SHA-256
    /// GitHub publishes for the asset, rename the running exe to .old, move the new one in,
    /// start it and quit. The new instance waits for us to exit, then deletes the .old file.
    /// </summary>
    internal class Updater
    {
        public const string Repo = "lennertvh1/RazerLite";
        const string AssetName = "RazerLite.exe";

        /// <summary>True when the user opted into development builds (prereleases from the dev branch).</summary>
        public Func<bool> DevChannel = () => false;
        /// <summary>Test hook: returns the GitHub API JSON instead of fetching it.</summary>
        public Func<bool, string> Fetch;
        /// <summary>Test hook: pretend to be this version.</summary>
        public Version CurrentOverride;
        Version Current { get { return CurrentOverride ?? Program.FullVersion; } }
        bool CurrentIsDev { get { return Current.Revision > 0; } }
        Version _latestFull;
        bool _latestIsDev;

        readonly object _lock = new object();
        public string LatestVersion { get; private set; }
        public string Notes { get; private set; }
        public string PageUrl { get; private set; }
        public string Error { get; private set; }
        public DateTime LastCheck { get; private set; }
        public bool Installing { get; private set; }
        string _assetUrl, _assetSha256;
        Timer _timer;

        public Action Quit = () => { };

        public bool Available
        {
            get
            {
                if (_latestFull == null || _assetUrl == null) return false;
                if (_latestFull > Current) return true;
                // Left the dev channel while running a dev build: offer the stable build, even if it's older.
                return !DevChannel() && CurrentIsDev && !_latestIsDev;
            }
        }

        /// <summary>The offered build is a step back to stable rather than an upgrade.</summary>
        public bool IsSwitchToStable { get { return Available && !_latestIsDev && CurrentIsDev && !(_latestFull > Current); } }

        /// <summary>"v2.1.1" -> 2.1.1.0, "v2.1.1-dev.15" -> 2.1.1.15</summary>
        public static Version ParseTag(string tag)
        {
            tag = (tag ?? "").TrimStart('v', 'V');
            int rev = 0;
            int dash = tag.IndexOf('-');
            if (dash >= 0)
            {
                var m = System.Text.RegularExpressions.Regex.Match(tag.Substring(dash), @"(\d+)$");
                if (m.Success) int.TryParse(m.Groups[1].Value, out rev);
                tag = tag.Substring(0, dash);
            }
            var parts = tag.Split('.');
            int a = 0, b = 0, c = 0;
            if (parts.Length > 0) int.TryParse(parts[0], out a);
            if (parts.Length > 1) int.TryParse(parts[1], out b);
            if (parts.Length > 2) int.TryParse(parts[2], out c);
            return new Version(a, b, c, rev);
        }

        public void StartBackground(Func<bool> enabled)
        {
            // First check shortly after start, then every 6 hours.
            _timer = new Timer(_ => { if (enabled()) CheckNow(); }, null, TimeSpan.FromSeconds(20), TimeSpan.FromHours(6));
        }

        public void CheckNow()
        {
            lock (_lock)
            {
                try
                {
                    bool dev = DevChannel();
                    string json = Fetch != null ? Fetch(dev) : Get("https://api.github.com/repos/" + Repo + (dev ? "/releases?per_page=30" : "/releases/latest"));
                    var ser = new JavaScriptSerializer { MaxJsonLength = int.MaxValue };
                    var candidates = new List<Dictionary<string, object>>();
                    if (dev)
                    {
                        foreach (Dictionary<string, object> r in ser.Deserialize<ArrayList>(json))
                            if (!(r.ContainsKey("draft") && r["draft"] is bool && (bool)r["draft"])) candidates.Add(r);
                    }
                    else candidates.Add(ser.Deserialize<Dictionary<string, object>>(json));

                    Dictionary<string, object> best = null; Version bestV = null; string bestUrl = null, bestSha = null;
                    foreach (var r in candidates)
                    {
                        var v = ParseTag(Convert.ToString(r["tag_name"]));
                        string url = null, sha = null;
                        foreach (Dictionary<string, object> a in (ArrayList)r["assets"])
                        {
                            if (!string.Equals(Convert.ToString(a["name"]), AssetName, StringComparison.OrdinalIgnoreCase)) continue;
                            url = Convert.ToString(a["browser_download_url"]);
                            object digest;
                            if (a.TryGetValue("digest", out digest) && digest != null && Convert.ToString(digest).StartsWith("sha256:"))
                                sha = Convert.ToString(digest).Substring(7).ToLowerInvariant();
                        }
                        if (url == null) continue;
                        if (bestV == null || v > bestV) { best = r; bestV = v; bestUrl = url; bestSha = sha; }
                    }
                    _latestFull = bestV; _assetUrl = bestUrl; _assetSha256 = bestSha;
                    _latestIsDev = bestV != null && bestV.Revision > 0;
                    LatestVersion = bestV == null ? null : bestV.Major + "." + bestV.Minor + "." + bestV.Build + (bestV.Revision > 0 ? "-dev." + bestV.Revision : "");
                    Notes = best != null && best.ContainsKey("body") ? Convert.ToString(best["body"]) : "";
                    PageUrl = best != null ? Convert.ToString(best["html_url"]) : null;
                    Error = null;
                    Log.Write("update check: latest " + LatestVersion + ", running " + Program.Version);
                }
                catch (WebException ex)
                {
                    var resp = ex.Response as HttpWebResponse;
                    Error = resp != null && resp.StatusCode == HttpStatusCode.NotFound ? "No releases published yet." : "Couldn't reach GitHub: " + ex.Message;
                }
                catch (Exception ex) { Error = "Update check failed: " + ex.Message; }
                LastCheck = DateTime.Now;
            }
        }

        /// <summary>Returns null on success (the app is about to restart), otherwise an error message.</summary>
        public string Install()
        {
            lock (_lock)
            {
                if (!Available) return "No update available.";
                string exe = Process.GetCurrentProcess().MainModule.FileName;
                string dir = Path.GetDirectoryName(exe);
                string tmp = Path.Combine(dir, "RazerLite.exe.download");
                string old = exe + ".old";
                try
                {
                    Installing = true;
                    using (var wc = new WebClient())
                    {
                        wc.Headers[HttpRequestHeader.UserAgent] = "RazerLite/" + Program.Version;
                        wc.DownloadFile(_assetUrl, tmp);
                    }
                    if (_assetSha256 != null)
                    {
                        string got;
                        using (var sha = SHA256.Create())
                        using (var f = File.OpenRead(tmp))
                            got = BitConverter.ToString(sha.ComputeHash(f)).Replace("-", "").ToLowerInvariant();
                        if (got != _assetSha256) { File.Delete(tmp); Installing = false; return "The download didn't match GitHub's checksum, so it wasn't installed."; }
                    }
                    if (File.Exists(old)) File.Delete(old);
                    File.Move(exe, old);
                    File.Move(tmp, exe);
                    Log.Write("update: installed " + LatestVersion + ", restarting");
                    Process.Start(new ProcessStartInfo(exe, "--updated --wait-pid=" + Process.GetCurrentProcess().Id) { UseShellExecute = false });
                    ThreadPool.QueueUserWorkItem(_ => { Thread.Sleep(400); Quit(); });
                    return null;
                }
                catch (UnauthorizedAccessException)
                {
                    Installing = false;
                    TryDelete(tmp);
                    return "RazerLite can't write to its own folder (" + dir + "). Move it to a folder you own, or download the update from GitHub.";
                }
                catch (Exception ex)
                {
                    Installing = false;
                    TryDelete(tmp);
                    if (!File.Exists(exe) && File.Exists(old)) { try { File.Move(old, exe); } catch { } }
                    return "Update failed: " + ex.Message;
                }
            }
        }

        /// <summary>Called at startup: wait for the previous instance, then remove its leftover.</summary>
        public static void AfterUpdate(string[] args)
        {
            foreach (var a in args)
            {
                if (!a.StartsWith("--wait-pid=")) continue;
                int pid;
                if (int.TryParse(a.Substring(11), out pid))
                    try { using (var p = Process.GetProcessById(pid)) p.WaitForExit(10000); } catch { }
            }
            try
            {
                string old = Process.GetCurrentProcess().MainModule.FileName + ".old";
                for (int i = 0; i < 10 && File.Exists(old); i++)
                {
                    try { File.Delete(old); } catch { Thread.Sleep(300); }
                }
            }
            catch { }
        }

        public Dictionary<string, object> StateJson()
        {
            return new Dictionary<string, object>
            {
                { "current", Program.Version }, { "latest", LatestVersion }, { "available", Available },
                { "notes", Notes }, { "url", PageUrl ?? "https://github.com/" + Repo + "/releases" },
                { "error", Error }, { "checked", LastCheck == DateTime.MinValue ? null : LastCheck.ToString("HH:mm") },
                { "isDevBuild", Program.IsDevBuild }, { "latestIsDev", _latestIsDev }, { "switchToStable", IsSwitchToStable },
                { "installing", Installing },
            };
        }

        static string Get(string url)
        {
            var req = (HttpWebRequest)WebRequest.Create(url);
            req.UserAgent = "RazerLite/" + Program.Version;
            req.Accept = "application/vnd.github+json";
            req.Timeout = 15000;
            using (var resp = req.GetResponse())
            using (var r = new StreamReader(resp.GetResponseStream())) return r.ReadToEnd();
        }

        static void TryDelete(string p) { try { if (File.Exists(p)) File.Delete(p); } catch { } }
    }
}
