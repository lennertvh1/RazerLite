using System;
using System.Collections.Generic;
using System.IO;
using System.Net;
using System.Net.Sockets;
using System.Reflection;
using System.Security.Cryptography;
using System.Text;
using System.Threading;
using System.Web.Script.Serialization;

namespace RazerLite
{
    /// <summary>
    /// Tiny HTTP server on 127.0.0.1 that serves the embedded UI and a JSON API.
    /// API calls need the per-session token, and the Host header must be the loopback
    /// address, so other web pages can't drive the mouse.
    /// </summary>
    internal class WebServer
    {
        readonly Controller _ctl;
        readonly TcpListener _listener;
        readonly byte[] _page;
        public readonly string Token;
        public readonly int Port;

        public string Url { get { return "http://127.0.0.1:" + Port + "/#t=" + Token; } }

        public WebServer(Controller ctl, int preferredPort)
        {
            _ctl = ctl;
            var rnd = new byte[16];
            using (var rng = RandomNumberGenerator.Create()) rng.GetBytes(rnd);
            Token = BitConverter.ToString(rnd).Replace("-", "").ToLowerInvariant();

            using (var s = Assembly.GetExecutingAssembly().GetManifestResourceStream("RazerLite.index.html"))
            using (var ms = new MemoryStream())
            {
                if (s != null) s.CopyTo(ms);
                _page = ms.ToArray();
            }

            try { _listener = new TcpListener(IPAddress.Loopback, preferredPort); _listener.Start(); }
            catch (SocketException) { _listener = new TcpListener(IPAddress.Loopback, 0); _listener.Start(); }
            Port = ((IPEndPoint)_listener.LocalEndpoint).Port;
            new Thread(AcceptLoop) { IsBackground = true, Name = "http" }.Start();
        }

        void AcceptLoop()
        {
            while (true)
            {
                TcpClient c;
                try { c = _listener.AcceptTcpClient(); } catch { return; }
                ThreadPool.QueueUserWorkItem(_ => Serve(c));
            }
        }

        void Serve(TcpClient client)
        {
            using (client)
            {
                try
                {
                    client.ReceiveTimeout = 5000;
                    var stream = client.GetStream();
                    string method, path; Dictionary<string, string> headers; byte[] body;
                    if (!ReadRequest(stream, out method, out path, out headers, out body)) return;

                    string host;
                    headers.TryGetValue("host", out host);
                    if (host != "127.0.0.1:" + Port && host != "localhost:" + Port) { Send(stream, 403, "text/plain", Encoding.UTF8.GetBytes("Forbidden")); return; }

                    int q = path.IndexOf('?');
                    if (q >= 0) path = path.Substring(0, q);

                    if (method == "GET" && (path == "/" || path == "/index.html"))
                    {
                        Send(stream, 200, "text/html; charset=utf-8", _page);
                        return;
                    }
                    if (!path.StartsWith("/api/")) { Send(stream, 404, "text/plain", Encoding.UTF8.GetBytes("Not found")); return; }

                    string tok;
                    if (!headers.TryGetValue("x-token", out tok) || !SlowEquals(tok, Token)) { Send(stream, 401, "text/plain", Encoding.UTF8.GetBytes("Unauthorized")); return; }

                    var json = new JavaScriptSerializer();
                    object response;
                    if (method == "GET" && path == "/api/state")
                    {
                        response = _ctl.Dev.Call(() => _ctl.State());
                    }
                    else if (method == "POST")
                    {
                        var data = body.Length > 0 ? json.Deserialize<Dictionary<string, object>>(Encoding.UTF8.GetString(body)) : new Dictionary<string, object>();
                        if (data == null) data = new Dictionary<string, object>();
                        response = _ctl.Dev.Call(() =>
                        {
                            var r = _ctl.Handle(path, data);
                            return new Dictionary<string, object> { { "ok", r.Ok }, { "message", r.Message }, { "state", _ctl.State() } };
                        }, 15000);
                    }
                    else { Send(stream, 405, "text/plain", Encoding.UTF8.GetBytes("Method not allowed")); return; }

                    Send(stream, 200, "application/json; charset=utf-8", Encoding.UTF8.GetBytes(json.Serialize(response)));
                }
                catch (Exception ex)
                {
                    try
                    {
                        var err = new JavaScriptSerializer().Serialize(new Dictionary<string, object> { { "ok", false }, { "message", ex.Message } });
                        Send(client.GetStream(), 500, "application/json; charset=utf-8", Encoding.UTF8.GetBytes(err));
                    }
                    catch { }
                }
            }
        }

        static bool SlowEquals(string a, string b)
        {
            if (a == null || b == null || a.Length != b.Length) return false;
            int diff = 0;
            for (int i = 0; i < a.Length; i++) diff |= a[i] ^ b[i];
            return diff == 0;
        }

        static bool ReadRequest(Stream s, out string method, out string path, out Dictionary<string, string> headers, out byte[] body)
        {
            method = path = null; body = new byte[0];
            headers = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            var head = new List<byte>();
            int b, matched = 0;
            while ((b = s.ReadByte()) >= 0)
            {
                head.Add((byte)b);
                matched = (b == "\r\n\r\n"[matched]) ? matched + 1 : (b == '\r' ? 1 : 0);
                if (matched == 4) break;
                if (head.Count > 16384) return false;
            }
            if (matched != 4) return false;
            var lines = Encoding.ASCII.GetString(head.ToArray()).Split(new[] { "\r\n" }, StringSplitOptions.None);
            var first = lines[0].Split(' ');
            if (first.Length < 2) return false;
            method = first[0].ToUpperInvariant();
            path = first[1];
            for (int i = 1; i < lines.Length; i++)
            {
                int c = lines[i].IndexOf(':');
                if (c > 0) headers[lines[i].Substring(0, c).Trim()] = lines[i].Substring(c + 1).Trim();
            }
            string cl;
            int len;
            if (headers.TryGetValue("content-length", out cl) && int.TryParse(cl, out len) && len > 0)
            {
                if (len > 65536) return false;
                body = new byte[len];
                int read = 0;
                while (read < len)
                {
                    int n = s.Read(body, read, len - read);
                    if (n <= 0) return false;
                    read += n;
                }
            }
            return true;
        }

        static void Send(Stream s, int code, string type, byte[] data)
        {
            string reason = code == 200 ? "OK" : code == 401 ? "Unauthorized" : code == 403 ? "Forbidden" : code == 404 ? "Not Found" : code == 405 ? "Method Not Allowed" : "Error";
            var h = "HTTP/1.1 " + code + " " + reason + "\r\n" +
                    "Content-Type: " + type + "\r\n" +
                    "Content-Length: " + data.Length + "\r\n" +
                    "Cache-Control: no-store\r\n" +
                    "X-Content-Type-Options: nosniff\r\n" +
                    "Referrer-Policy: no-referrer\r\n" +
                    "Content-Security-Policy: default-src 'self' 'unsafe-inline' data:; connect-src 'self'; frame-ancestors 'none'\r\n" +
                    "Connection: close\r\n\r\n";
            var hb = Encoding.ASCII.GetBytes(h);
            s.Write(hb, 0, hb.Length);
            s.Write(data, 0, data.Length);
            s.Flush();
        }
    }
}
