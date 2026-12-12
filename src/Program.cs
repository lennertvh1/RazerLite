using System;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.IO;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows.Forms;
using Microsoft.Win32;

[assembly: System.Reflection.AssemblyTitle("RazerLite")]
[assembly: System.Reflection.AssemblyProduct("RazerLite")]
[assembly: System.Reflection.AssemblyVersion("2.2.0.0")]

namespace RazerLite
{
    internal static class Program
    {
        [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h, int msg, IntPtr w, IntPtr l);
        [DllImport("user32.dll")] static extern uint RegisterWindowMessage(string s);

        public static int WM_SHOWME = -1;
        /// <summary>Stable builds are X.Y.Z.0; CI dev builds carry the run number as the 4th part.</summary>
        public static Version FullVersion { get { return typeof(Program).Assembly.GetName().Version; } }
        public static bool IsDevBuild { get { return FullVersion.Revision > 0; } }
        public static string Version
        {
            get
            {
                var v = FullVersion;
                return v.Major + "." + v.Minor + "." + v.Build + (v.Revision > 0 ? "-dev." + v.Revision : "");
            }
        }

        [STAThread]
        static void Main(string[] args)
        {
            if (Array.Exists(args, x => x == "--selftest")) { Environment.Exit(SelfTest.Run()); }
            if (Array.Exists(args, x => x == "--check-update"))
            {
                // Diagnostics: print what the updater would offer. Add --dev for the development channel.
                try { System.Net.ServicePointManager.SecurityProtocol |= (System.Net.SecurityProtocolType)3072; } catch { }
                bool dev = Array.Exists(args, x => x == "--dev");
                var u = new Updater { DevChannel = () => dev };
                // Test hooks: --as=2.1.1.5 pretends to be that version; --json=<file> reads the API reply from a file.
                foreach (var a in args)
                {
                    if (a.StartsWith("--as=")) u.CurrentOverride = new Version(a.Substring(5));
                    if (a.StartsWith("--json=")) { var f = a.Substring(7); u.Fetch = _ => System.IO.File.ReadAllText(f); }
                }
                u.CheckNow();
                Console.WriteLine(new System.Web.Script.Serialization.JavaScriptSerializer().Serialize(u.StateJson()));
                Environment.Exit(0);
            }
            Log.Write("---- RazerLite " + Program.Version + " starting, args: " + string.Join(" ", args) + ", .NET " + Environment.Version + ", " + Environment.OSVersion);
            AppDomain.CurrentDomain.UnhandledException += (s, e) => Fatal(e.ExceptionObject as Exception);
            Application.ThreadException += (s, e) => Fatal(e.Exception);
            Application.SetUnhandledExceptionMode(UnhandledExceptionMode.CatchException);

            Func<string, bool> Has = a => Array.Exists(args, x => x.Equals(a, StringComparison.OrdinalIgnoreCase));
            // GitHub only speaks TLS 1.2+; .NET 4.5 doesn't enable it by default.
            try { System.Net.ServicePointManager.SecurityProtocol |= (System.Net.SecurityProtocolType)3072; } catch { }
            if (Has("--updated") || Array.Exists(args, x => x.StartsWith("--wait-pid="))) Updater.AfterUpdate(args);
            try { WM_SHOWME = (int)RegisterWindowMessage("RazerLite2_ShowMe"); } catch { }

            bool created;
            using (var mutex = new Mutex(true, "RazerLite2_SingleInstance", out created))
            {
                if (!created)
                {
                    // Already running: ask that instance to open its window.
                    Log.Write("another instance is running, asking it to open the window");
                    try { PostMessage(new IntPtr(0xFFFF), WM_SHOWME, IntPtr.Zero, IntPtr.Zero); } catch { }
                    return;
                }
                Application.EnableVisualStyles();
                Application.SetCompatibleTextRenderingDefault(false);
                Host host;
                try { host = new Host(openUi: !Has("--tray") || Has("--updated"), demo: Has("--demo"), noBrowser: Has("--no-browser")); }
                catch (Exception ex) { Fatal(ex); return; }
                Log.Write("running");
                Application.Run(host);
                Log.Write("exited normally");
            }
        }

        static void Fatal(Exception ex)
        {
            Log.Write("FATAL: " + ex);
            try
            {
                MessageBox.Show("RazerLite ran into a problem and has to close.\n\n" + (ex == null ? "Unknown error" : ex.GetType().Name + ": " + ex.Message) +
                    "\n\nDetails were written to " + System.IO.Path.Combine(Settings.Dir, "log.txt"), "RazerLite", MessageBoxButtons.OK, MessageBoxIcon.Error);
            }
            catch { }
            Environment.Exit(1);
        }
    }

    /// <summary>Finds the RazerLite app window (an Edge --app window titled "RazerLite").</summary>
    internal static class UiWindows
    {
        delegate bool EnumProc(IntPtr hwnd, IntPtr lParam);
        [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc cb, IntPtr lParam);
        [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr hwnd, System.Text.StringBuilder sb, int max);
        [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
        [DllImport("user32.dll")] static extern bool IsIconic(IntPtr hwnd);
        [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr hwnd, int cmd);
        [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr hwnd);
        [DllImport("user32.dll")] static extern bool PostMessage(IntPtr hwnd, uint msg, IntPtr w, IntPtr l);
        const int SW_RESTORE = 9;
        const uint WM_CLOSE = 0x0010;

        public static System.Collections.Generic.List<IntPtr> Find()
        {
            var found = new System.Collections.Generic.List<IntPtr>();
            var sb = new System.Text.StringBuilder(256);
            try
            {
                EnumWindows((h, l) =>
                {
                    if (!IsWindowVisible(h)) return true;
                    sb.Length = 0;
                    GetWindowText(h, sb, sb.Capacity);
                    string title = sb.ToString();
                    if (title != "RazerLite" && !title.StartsWith("RazerLite - ")) return true;
                    uint pid;
                    GetWindowThreadProcessId(h, out pid);
                    try
                    {
                        using (var p = Process.GetProcessById((int)pid))
                            if (p.ProcessName.Equals("msedge", StringComparison.OrdinalIgnoreCase)) found.Add(h);
                    }
                    catch { }
                    return true;
                }, IntPtr.Zero);
            }
            catch (Exception ex) { Log.Write("ui windows: " + ex.Message); }
            return found;
        }

        public static void Focus(IntPtr h)
        {
            if (IsIconic(h)) ShowWindow(h, SW_RESTORE);
            SetForegroundWindow(h);
        }

        public static void CloseAll()
        {
            foreach (var h in Find()) PostMessage(h, WM_CLOSE, IntPtr.Zero, IntPtr.Zero);
        }
    }

    /// <summary>Invisible window that owns the tray icon, the OSD and the app lifetime.</summary>
    internal class Host : Form
    {
        const string RunKey = @"Software\Microsoft\Windows\CurrentVersion\Run";

        readonly Settings _cfg = Settings.Load();
        readonly Controller _ctl;
        readonly WebServer _web;
        readonly NotifyIcon _tray = new NotifyIcon();
        readonly Osd _osd = new Osd();
        readonly bool _noBrowser;
        MouseHook _hook;

        public Host(bool openUi, bool demo, bool noBrowser)
        {
            _noBrowser = noBrowser;
            ShowInTaskbar = false;
            FormBorderStyle = FormBorderStyle.None;
            CreateHandle();

            _ctl = new Controller(_cfg, demo);
            _ctl.Flash = s => { try { BeginInvoke((Action)(() => _osd.Flash(s))); } catch { } };
            _ctl.TrayText = s => { try { BeginInvoke((Action)(() => _tray.Text = s.Length > 63 ? s.Substring(0, 63) : s)); } catch { } };
            _ctl.GetAutostart = IsAutostart;
            _ctl.SetAutostart = SetAutostart;
            _ctl.HookActive = () => _hook != null && _hook.Active;
            _ctl.Updater = new Updater { Quit = () => { try { BeginInvoke((Action)Quit); } catch { } } };
            _ctl.Updater.DevChannel = () => _cfg.GetBool("opt.devchannel", false);
            if (!demo) _ctl.Updater.StartBackground(() => _cfg.GetBool("opt.autoupdate", true));

            StartHookThread();
            Log.Write("hook: " + (_hook != null && _hook.Active ? "active" : "NOT active"));
            _web = new WebServer(_ctl, 47321);
            Log.Write("web server on port " + _web.Port);
            Console.WriteLine("RazerLite UI: " + _web.Url);
            SetupTray();
            Log.Write("tray icon ready");
            _ctl.Start();
            if (openUi) BeginInvoke((Action)OpenUi);
            else _tray.ShowBalloonTip(2500, "RazerLite", "Running in the tray.", ToolTipIcon.Info);
        }

        protected override void SetVisibleCore(bool value) { base.SetVisibleCore(false); }

        void StartHookThread()
        {
            // The hook gets its own thread + message loop so nothing can delay mouse input.
            var ready = new ManualResetEventSlim(false);
            var t = new Thread(() =>
            {
                try { _hook = new MouseHook { Handler = _ctl.OnHook }; }
                catch (Exception ex) { Log.Write("hook: " + ex.Message); _hook = null; }
                ready.Set();
                if (_hook != null && _hook.Active) Application.Run();
            }) { IsBackground = true, Name = "hook" };
            t.SetApartmentState(ApartmentState.STA);
            t.Priority = ThreadPriority.AboveNormal;
            t.Start();
            ready.Wait(3000);
        }

        void SetupTray()
        {
            _tray.Icon = AppIcon.Make(16);
            _tray.Text = "RazerLite";
            _tray.Visible = true;
            var menu = new ContextMenuStrip();
            menu.Items.Add("Open RazerLite", null, (s, e) => OpenUi());
            menu.Items.Add("Next DPI stage", null, (s, e) => _ctl.Dev.Post(() => _ctl.DpiStep(1, true)));
            menu.Items.Add(new ToolStripSeparator());
            menu.Items.Add("Quit", null, (s, e) => Quit());
            _tray.ContextMenuStrip = menu;
            _tray.MouseClick += (s, e) => { if (e.Button == MouseButtons.Left) OpenUi(); };
        }

        void OpenUi()
        {
            if (_noBrowser) return;
            // Already open: bring that window forward instead of opening a second one.
            var open = UiWindows.Find();
            if (open.Count > 0) { UiWindows.Focus(open[0]); return; }
            string url = _web.Url;
            string edge = FindEdge();
            Log.Write("opening UI with " + (edge ?? "default browser"));
            try
            {
                if (edge != null)
                {
                    string profile = Path.Combine(Settings.Dir, "ui-profile");
                    var psi = new ProcessStartInfo(edge,
                        "--app=\"" + url + "\" --user-data-dir=\"" + profile + "\" --window-size=1120,760 " +
                        "--no-first-run --no-default-browser-check --disable-sync --disable-features=msEdgeSidebarV2,msHubApps")
                    { UseShellExecute = false };
                    Process.Start(psi);
                }
                else Process.Start(url);
            }
            catch (Exception ex)
            {
                Log.Write("open ui: " + ex.Message);
                try { Process.Start(url); } catch { }
            }
        }

        static string FindEdge()
        {
            try
            {
                foreach (var root in new[] { Registry.CurrentUser, Registry.LocalMachine })
                    using (var k = root.OpenSubKey(@"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\msedge.exe"))
                    {
                        var p = k == null ? null : k.GetValue(null) as string;
                        if (!string.IsNullOrEmpty(p) && File.Exists(p)) return p;
                    }
            }
            catch { }
            foreach (var env in new[] { "ProgramFiles(x86)", "ProgramFiles", "LocalAppData" })
            {
                var dir = Environment.GetEnvironmentVariable(env);
                if (string.IsNullOrEmpty(dir)) continue;
                var p = Path.Combine(dir, @"Microsoft\Edge\Application\msedge.exe");
                if (File.Exists(p)) return p;
            }
            return null;
        }

        protected override void WndProc(ref Message m)
        {
            if (Program.WM_SHOWME > 0 && m.Msg == Program.WM_SHOWME) OpenUi();
            base.WndProc(ref m);
        }

        void Quit()
        {
            // The window is a separate Edge process; close it too, so quitting (or updating) leaves nothing behind.
            UiWindows.CloseAll();
            _tray.Visible = false;
            if (_hook != null) _hook.Dispose();
            _ctl.Shutdown();
            Application.Exit();
        }

        static bool IsAutostart()
        {
            try { using (var k = Registry.CurrentUser.OpenSubKey(RunKey)) return k != null && k.GetValue("RazerLite") != null; }
            catch { return false; }
        }

        static void SetAutostart(bool on)
        {
            using (var k = Registry.CurrentUser.CreateSubKey(RunKey))
            {
                if (on) k.SetValue("RazerLite", "\"" + Application.ExecutablePath + "\" --tray");
                else k.DeleteValue("RazerLite", false);
            }
        }
    }

    /// <summary>Small on-screen badge next to the cursor when the DPI changes.</summary>
    internal class Osd : Form
    {
        readonly System.Windows.Forms.Timer _t = new System.Windows.Forms.Timer { Interval = 1300 };
        string _text = "";
        static readonly Color Accent = Color.FromArgb(68, 214, 44);

        public Osd()
        {
            FormBorderStyle = FormBorderStyle.None; ShowInTaskbar = false; TopMost = true;
            StartPosition = FormStartPosition.Manual; BackColor = Color.FromArgb(22, 22, 22);
            Size = new Size(210, 44); DoubleBuffered = true;
            _t.Tick += (s, e) => { _t.Stop(); Hide(); };
        }

        protected override bool ShowWithoutActivation { get { return true; } }
        protected override CreateParams CreateParams
        {
            get { var cp = base.CreateParams; cp.ExStyle |= 0x08000000 | 0x80 | 0x20; return cp; }
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            var g = e.Graphics;
            g.SmoothingMode = SmoothingMode.AntiAlias;
            using (var b = new SolidBrush(Accent)) g.FillRectangle(b, 0, 0, 4, Height);
            using (var f = new Font("Segoe UI Semibold", 11f))
                TextRenderer.DrawText(g, _text, f, new Rectangle(12, 0, Width - 16, Height), Color.White, TextFormatFlags.VerticalCenter | TextFormatFlags.Left);
        }

        public void Flash(string text)
        {
            _text = text;
            var p = Cursor.Position;
            Location = new Point(p.X + 20, p.Y + 20);
            if (!Visible) Show();
            Invalidate();
            _t.Stop(); _t.Start();
        }
    }

    internal static class AppIcon
    {
        [DllImport("user32.dll")] static extern bool DestroyIcon(IntPtr h);

        public static Icon Make(int size)
        {
            using (var bmp = new Bitmap(size, size))
            {
                using (var g = Graphics.FromImage(bmp))
                {
                    g.SmoothingMode = SmoothingMode.AntiAlias;
                    float s = size / 32f;
                    using (var bg = new SolidBrush(Color.FromArgb(20, 20, 20))) g.FillEllipse(bg, 0, 0, size - 1, size - 1);
                    var r = new RectangleF(10 * s, 5 * s, 12 * s, 21 * s);
                    using (var path = new GraphicsPath())
                    {
                        path.AddArc(r.X, r.Y, r.Width, r.Width, 180, 180);
                        path.AddArc(r.X, r.Bottom - r.Width, r.Width, r.Width, 0, 180);
                        path.CloseFigure();
                        using (var pen = new Pen(Color.FromArgb(68, 214, 44), Math.Max(1.5f, 2.2f * s))) g.DrawPath(pen, path);
                    }
                    using (var pen = new Pen(Color.FromArgb(68, 214, 44), Math.Max(1f, 1.8f * s))) g.DrawLine(pen, 16 * s, 8 * s, 16 * s, 13 * s);
                }
                IntPtr h = bmp.GetHicon();
                var ico = (Icon)Icon.FromHandle(h).Clone();
                try { DestroyIcon(h); } catch { }
                return ico;
            }
        }
    }
}
