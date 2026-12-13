#![cfg_attr(not(windows), allow(dead_code))]
//! Virtual audio devices like SteelSeries Sonar: Game, Chat and Media outputs that apps can pick,
//! each with its own volume, mixed (with ChatMix) into one real output such as a headset.
//!
//! Windows: the three outputs are VB-Audio virtual cables (signed drivers, installed once); a mixer
//! thread captures what apps play into them and plays the mix on the real output.
//! Linux: PipeWire/PulseAudio null sinks with loopbacks to the real output; no mixer of our own.
//! The whole feature can be switched off, which stops the mixer and puts the defaults back.

use crate::settings::Settings;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(not(any(windows, target_os = "linux")))]
mod other;
#[cfg(windows)]
pub mod windows;

pub const CHANNELS: [&str; 3] = ["game", "chat", "media"];
pub const DEFAULT_NAMES: [&str; 3] = ["Game", "Chat", "Media"];
/// Apps that belong to a channel when it has no device of its own (Windows): matched by exe name.
pub const DEFAULT_APPS: [&str; 3] = [
    "",
    "discord.exe,ms-teams.exe,teams.exe,zoom.exe,slack.exe,ts3client_win64.exe,teamspeak.exe,mumble.exe,whatsapp.exe",
    "spotify.exe,vlc.exe,applemusic.exe,itunes.exe,tidal.exe,deezer.exe,foobar2000.exe,musicbee.exe",
];

#[derive(Clone, Debug, PartialEq)]
pub struct Channel {
    pub name: String,
    /// The virtual output this channel uses (an endpoint id on Windows, a sink name on Linux).
    pub endpoint: String,
    pub volume: u8,
    pub muted: bool,
    /// Without a device: these apps (exe names, lower case) go straight to the output, with this
    /// channel's volume applied to them.
    pub apps: Vec<String>,
}

impl Channel {
    pub fn app_mode(&self) -> bool {
        self.endpoint.is_empty() && !self.apps.is_empty()
    }
}

pub fn parse_apps(s: &str) -> Vec<String> {
    let mut v: Vec<String> = s.split(',').map(|a| a.trim().to_lowercase()).filter(|a| !a.is_empty()).collect();
    v.dedup();
    v
}

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub enabled: bool,
    pub channels: [Channel; 3],
    /// The real output the mix goes to; empty = the default output when the mixer was switched on.
    pub output: String,
    /// -100 = only game, 0 = both full, 100 = only chat.
    pub chatmix: i32,
    /// Make Game the default output and Chat the default communications device while on.
    pub set_defaults: bool,
}

impl Config {
    pub fn load(s: &Settings) -> Config {
        let ch = |i: usize| Channel {
            name: s.get(&format!("audio.{}.name", CHANNELS[i]), DEFAULT_NAMES[i]),
            endpoint: s.get(&format!("audio.{}.endpoint", CHANNELS[i]), ""),
            volume: s.get_int(&format!("audio.{}.volume", CHANNELS[i]), 100).clamp(0, 100) as u8,
            muted: s.get_bool(&format!("audio.{}.muted", CHANNELS[i]), false),
            apps: parse_apps(&s.get(&format!("audio.{}.apps", CHANNELS[i]), DEFAULT_APPS[i])),
        };
        Config {
            enabled: s.get_bool("audio.enabled", false),
            channels: [ch(0), ch(1), ch(2)],
            output: s.get("audio.output", ""),
            chatmix: s.get_int("audio.chatmix", 0).clamp(-100, 100) as i32,
            set_defaults: s.get_bool("audio.defaults", true),
        }
    }

    pub fn save(&self, s: &mut Settings) {
        s.set_bool("audio.enabled", self.enabled);
        for (i, c) in self.channels.iter().enumerate() {
            s.set(&format!("audio.{}.name", CHANNELS[i]), &c.name);
            s.set(&format!("audio.{}.endpoint", CHANNELS[i]), &c.endpoint);
            s.set(&format!("audio.{}.volume", CHANNELS[i]), c.volume);
            s.set_bool(&format!("audio.{}.muted", CHANNELS[i]), c.muted);
            s.set(&format!("audio.{}.apps", CHANNELS[i]), c.apps.join(","));
        }
        s.set("audio.output", &self.output);
        s.set("audio.chatmix", self.chatmix);
        s.set_bool("audio.defaults", self.set_defaults);
    }

    /// Linear gain per channel: its volume, mute and ChatMix together.
    pub fn gains(&self) -> [f32; 3] {
        let mix = self.chatmix as f32 / 100.0;
        let chatmix = [if mix > 0.0 { 1.0 - mix } else { 1.0 }, if mix < 0.0 { 1.0 + mix } else { 1.0 }, 1.0];
        let mut g = [0.0; 3];
        for i in 0..3 {
            let c = &self.channels[i];
            // A volume curve that feels even: 50% is about -12 dB, not -6 dB.
            let v = c.volume as f32 / 100.0;
            g[i] = if c.muted { 0.0 } else { v * v * chatmix[i] };
        }
        g
    }
}

/// An audio output the system knows.
#[derive(Clone, Debug, Default)]
pub struct Endpoint {
    pub id: String,
    pub name: String,
    /// Which channel's virtual cable this looks like (by driver name), if any.
    pub cable: Option<usize>,
    /// USB vendor and product id, when the output is a USB device.
    pub usb: Option<(u16, u16)>,
    pub is_default: bool,
}

impl Endpoint {
    pub fn json(&self) -> Value {
        json!({ "id": self.id, "name": self.name, "cable": self.cable.map(|c| CHANNELS[c]), "isDefault": self.is_default,
                "usb": self.usb.map(|(v, p)| format!("{v:04X}:{p:04X}")) })
    }
}

/// Live values the mixer and the UI share.
pub struct Shared {
    pub gains: [AtomicU32; 3],
    pub peaks: [AtomicU32; 3],
    pub running: AtomicBool,
    pub stop: AtomicBool,
    pub error: Mutex<Option<String>>,
    /// Progress of a driver install, shown in the UI.
    pub task: Mutex<Option<(bool, String)>>,
}

impl Shared {
    pub fn new() -> Arc<Shared> {
        Arc::new(Shared {
            gains: Default::default(),
            peaks: Default::default(),
            running: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            error: Mutex::new(None),
            task: Mutex::new(None),
        })
    }
    pub fn set_gains(&self, g: [f32; 3]) {
        for i in 0..3 {
            self.gains[i].store(g[i].to_bits(), Ordering::Relaxed);
        }
    }
    pub fn gain(&self, i: usize) -> f32 {
        f32::from_bits(self.gains[i].load(Ordering::Relaxed))
    }
    pub fn set_error(&self, e: Option<String>) {
        if let Ok(mut x) = self.error.lock() {
            *x = e;
        }
    }
    pub fn set_task(&self, busy: bool, msg: &str) {
        if let Ok(mut t) = self.task.lock() {
            *t = Some((busy, msg.to_string()));
        }
    }
}

/// Mixes the three channels into one stereo stream (interleaved f32), with a small buffer per
/// channel that absorbs the clock differences between the virtual cables and the real output.
pub struct Mixer {
    pub queues: [std::collections::VecDeque<f32>; 3],
    /// Frames kept per channel at most; older audio is dropped so latency stays low.
    pub max_frames: usize,
}

impl Mixer {
    pub fn new(max_frames: usize) -> Mixer {
        Mixer { queues: Default::default(), max_frames }
    }

    pub fn push(&mut self, ch: usize, samples: &[f32]) {
        let q = &mut self.queues[ch];
        q.extend(samples.iter().copied());
        let max = self.max_frames * 2;
        if q.len() > max {
            let drop = (q.len() - max + 1) & !1; // whole frames
            q.drain(..drop.min(q.len()));
        }
    }

    /// Mixes `frames` frames; channels without enough audio play silence for the rest.
    /// Returns the peak per channel (after gain) for the level meters.
    pub fn mix(&mut self, frames: usize, gains: [f32; 3], out: &mut Vec<f32>) -> [f32; 3] {
        out.clear();
        out.resize(frames * 2, 0.0);
        let mut peaks = [0f32; 3];
        for ch in 0..3 {
            let q = &mut self.queues[ch];
            let n = q.len().min(frames * 2) & !1;
            let g = gains[ch];
            for (o, s) in out.iter_mut().zip(q.drain(..n)) {
                let v = s * g;
                peaks[ch] = peaks[ch].max(v.abs());
                *o += v;
            }
        }
        for o in out.iter_mut() {
            // Soft clip instead of hard clipping when everything is loud at once.
            if o.abs() > 0.95 {
                *o = o.signum() * (0.95 + 0.05 * ((o.abs() - 0.95) / 0.05).tanh());
            }
        }
        peaks
    }
}

/// What a platform provides.
pub trait Backend: Send {
    /// Every output the system has.
    fn endpoints(&mut self) -> Vec<Endpoint>;
    /// Starts, restarts or stops according to `cfg` (`cfg.enabled`). Returns a problem to show, if any.
    fn apply(&mut self, cfg: &Config, prev: &Config, settings: &mut Settings) -> Result<(), String>;
    /// Gains changed (volume, mute, ChatMix): no restart needed.
    fn gains_changed(&mut self, cfg: &Config);
    /// Installs the virtual cables (Windows). `what`: "cable" or "ab".
    fn install(&mut self, what: &str, cfg: &Config) -> Result<String, String>;
    /// Gives the virtual outputs the channel names.
    fn rename(&mut self, cfg: &Config) -> Result<String, String>;
    /// Apps that are playing sound right now (exe names), to put them in a channel.
    fn sessions(&mut self) -> Vec<String> {
        Vec::new()
    }
    /// Does this platform need drivers installed?
    fn needs_drivers(&self) -> bool;
    fn supported(&self) -> bool;
}

pub fn backend(shared: Arc<Shared>) -> Box<dyn Backend> {
    #[cfg(windows)]
    return Box::new(windows::WinBackend::new(shared));
    #[cfg(target_os = "linux")]
    return Box::new(linux::LinuxBackend::new(shared));
    #[cfg(not(any(windows, target_os = "linux")))]
    return Box::new(other::Unsupported::new(shared));
}

/// For --demo: a PC with the three cables installed, speakers and a Fractal Scape.
struct Demo {
    shared: Arc<Shared>,
    cable: bool,
    ab: bool,
}

impl Backend for Demo {
    fn endpoints(&mut self) -> Vec<Endpoint> {
        let ep = |id: &str, name: &str, cable: Option<usize>, usb: Option<(u16, u16)>, d: bool| Endpoint { id: id.into(), name: name.into(), cable, usb, is_default: d };
        let mut v = vec![
            ep("demo-speakers", "Speakers (Realtek(R) Audio)", None, None, false),
            ep("demo-scape", "Headphones (Fractal Design Scape)", None, Some((0x36BC, 0x0001)), true),
        ];
        if self.cable {
            v.push(ep("demo-game", "Game (VB-Audio Virtual Cable)", Some(0), None, false));
        }
        if self.ab {
            v.push(ep("demo-chat", "Chat (VB-Audio Cable A)", Some(1), None, false));
            v.push(ep("demo-media", "Media (VB-Audio Cable B)", Some(2), None, false));
        }
        v
    }
    fn apply(&mut self, cfg: &Config, _prev: &Config, _st: &mut Settings) -> Result<(), String> {
        self.shared.running.store(cfg.enabled, Ordering::Relaxed);
        self.gains_changed(cfg);
        Ok(())
    }
    fn gains_changed(&mut self, cfg: &Config) {
        let g = cfg.gains();
        let level = [0.62f32, 0.35, 0.48];
        for i in 0..3 {
            let v = if cfg.enabled { level[i] * g[i] } else { 0.0 };
            self.shared.peaks[i].store(v.to_bits(), Ordering::Relaxed);
        }
    }
    fn sessions(&mut self) -> Vec<String> {
        ["cs2.exe", "discord.exe", "spotify.exe", "chrome.exe"].iter().map(|s| s.to_string()).collect()
    }
    fn install(&mut self, what: &str, _cfg: &Config) -> Result<String, String> {
        if what == "ab" { self.ab = true } else { self.cable = true }
        self.shared.set_task(false, "Installed and named the outputs (demo).");
        Ok("Installed (demo).".into())
    }
    fn rename(&mut self, _cfg: &Config) -> Result<String, String> {
        Ok("Renamed (demo).".into())
    }
    fn needs_drivers(&self) -> bool {
        true
    }
    fn supported(&self) -> bool {
        true
    }
}

pub struct Manager {
    pub cfg: Config,
    pub shared: Arc<Shared>,
    backend: Box<dyn Backend>,
    endpoints: Vec<Endpoint>,
    endpoints_at: Option<std::time::Instant>,
    apps: Vec<String>,
}

impl Manager {
    pub fn new(settings: &mut Settings, demo: bool) -> Manager {
        let shared = Shared::new();
        let b: Box<dyn Backend> = if demo { Box::new(Demo { shared: shared.clone(), cable: false, ab: false }) } else { backend(shared.clone()) };
        let cfg = if demo { Config::load(&Settings::default()) } else { Config::load(settings) };
        let mut m = Manager { cfg, shared, backend: b, endpoints: Vec::new(), endpoints_at: None, apps: Vec::new() };
        m.shared.set_gains(m.cfg.gains());
        m.refresh_endpoints(true);
        m.auto_assign();
        if m.cfg.enabled {
            let off = Config { enabled: false, ..m.cfg.clone() };
            if let Err(e) = m.backend.apply(&m.cfg.clone(), &off, settings) {
                m.shared.set_error(Some(e));
            }
        }
        m
    }

    fn refresh_endpoints(&mut self, force: bool) {
        if force || self.endpoints_at.map_or(true, |t| t.elapsed().as_secs() >= 5) {
            self.endpoints = self.backend.endpoints();
            self.apps = self.backend.sessions();
            self.endpoints_at = Some(std::time::Instant::now());
        }
    }

    /// Channels without an output get the matching virtual cable, if one is installed.
    fn auto_assign(&mut self) -> bool {
        let mut changed = false;
        for i in 0..3 {
            let current = &self.cfg.channels[i].endpoint;
            if !current.is_empty() && self.endpoints.iter().any(|e| &e.id == current) {
                continue;
            }
            if let Some(e) = self.endpoints.iter().find(|e| e.cable == Some(i)) {
                self.cfg.channels[i].endpoint = e.id.clone();
                changed = true;
            }
        }
        changed
    }

    /// The real output in use: the chosen one, or the default output when that isn't one of ours.
    pub fn output_endpoint(&self) -> Option<&Endpoint> {
        if !self.cfg.output.is_empty() {
            return self.endpoints.iter().find(|e| e.id == self.cfg.output);
        }
        let ours: Vec<&str> = self.cfg.channels.iter().map(|c| c.endpoint.as_str()).collect();
        self.endpoints.iter().find(|e| e.is_default && !ours.contains(&e.id.as_str()))
    }

    /// Channel names a device's USB ids are the mixer output for, so its page can show a badge.
    pub fn linked(&self, vid: u16, pid: u16) -> bool {
        self.cfg.enabled && self.output_endpoint().and_then(|e| e.usb).is_some_and(|(v, p)| v == vid && (p == pid || pid == 0))
    }

    pub fn state_json(&mut self) -> Value {
        self.refresh_endpoints(false);
        if self.auto_assign() {
            // A cable appeared (just installed): nothing to save until the user changes something.
        }
        let s = &self.shared;
        let task = s.task.lock().ok().and_then(|t| t.clone());
        let missing: Vec<&str> = (0..3).filter(|i| !self.endpoints.iter().any(|e| e.id == self.cfg.channels[*i].endpoint)).map(|i| CHANNELS[i]).collect();
        let cable_installed = |i: usize| self.endpoints.iter().any(|e| e.cable == Some(i));
        json!({
            "supported": self.backend.supported(),
            "needsDrivers": self.backend.needs_drivers(),
            "enabled": self.cfg.enabled,
            "running": s.running.load(Ordering::Relaxed),
            "error": s.error.lock().ok().and_then(|e| e.clone()),
            "task": task.map(|(busy, msg)| json!({"busy": busy, "message": msg})),
            "chatmix": self.cfg.chatmix,
            "setDefaults": self.cfg.set_defaults,
            "output": self.cfg.output,
            "outputResolved": self.output_endpoint().map(|e| e.id.clone()),
            "missing": missing,
            "cables": (0..3).filter(|i| cable_installed(*i)).map(|i| CHANNELS[i]).collect::<Vec<_>>(),
            "apps": self.apps,
            "channels": (0..3).map(|i| {
                let c = &self.cfg.channels[i];
                let mode = if !c.endpoint.is_empty() { "device" } else if c.app_mode() { "apps" } else { "none" };
                json!({ "id": CHANNELS[i], "name": c.name, "endpoint": c.endpoint, "volume": c.volume, "muted": c.muted, "apps": c.apps, "mode": mode,
                        "peak": f32::from_bits(s.peaks[i].load(Ordering::Relaxed)) })
            }).collect::<Vec<_>>(),
            "endpoints": self.endpoints.iter().map(Endpoint::json).collect::<Vec<_>>(),
        })
    }

    /// API: "audio" with a partial config, "audio/install", "audio/rename".
    pub fn handle(&mut self, path: &str, body: &Value, settings: &mut Settings) -> (bool, String) {
        match path {
            "audio/install" => {
                let what = body.get("what").and_then(Value::as_str).unwrap_or("cable").to_string();
                return match self.backend.install(&what, &self.cfg) {
                    Ok(m) => (true, m),
                    Err(e) => (false, e),
                };
            }
            "audio/rename" => {
                return match self.backend.rename(&self.cfg) {
                    Ok(m) => (true, m),
                    Err(e) => (false, e),
                };
            }
            "audio/refresh" => {
                self.refresh_endpoints(true);
                self.auto_assign();
                return (true, String::new());
            }
            _ => {}
        }
        let prev = self.cfg.clone();
        let mut next = prev.clone();
        if let Some(v) = body.get("enabled").and_then(Value::as_bool) {
            next.enabled = v;
        }
        if let Some(v) = body.get("chatmix").and_then(Value::as_i64) {
            next.chatmix = v.clamp(-100, 100) as i32;
        }
        if let Some(v) = body.get("setDefaults").and_then(Value::as_bool) {
            next.set_defaults = v;
        }
        if let Some(v) = body.get("output").and_then(Value::as_str) {
            next.output = v.to_string();
        }
        if let Some(chs) = body.get("channels").and_then(Value::as_object) {
            for (i, id) in CHANNELS.iter().enumerate() {
                let Some(c) = chs.get(*id) else { continue };
                let ch = &mut next.channels[i];
                if let Some(v) = c.get("name").and_then(Value::as_str) {
                    let n: String = v.trim().chars().filter(|c| !c.is_control()).take(32).collect();
                    ch.name = if n.is_empty() { DEFAULT_NAMES[i].to_string() } else { n };
                }
                if let Some(v) = c.get("endpoint").and_then(Value::as_str) {
                    ch.endpoint = v.to_string();
                }
                if let Some(v) = c.get("volume").and_then(Value::as_i64) {
                    ch.volume = v.clamp(0, 100) as u8;
                }
                if let Some(v) = c.get("muted").and_then(Value::as_bool) {
                    ch.muted = v;
                }
                if let Some(v) = c.get("apps").and_then(Value::as_array) {
                    ch.apps = parse_apps(&v.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(","));
                }
            }
        }
        if next == prev {
            return (true, String::new());
        }
        self.cfg = next.clone();
        self.shared.set_gains(self.cfg.gains());
        // Volume, mute and ChatMix apply live; anything else restarts the outputs.
        let structural = |c: &Config| (c.enabled, c.output.clone(), c.set_defaults, c.channels.iter().map(|x| (x.endpoint.clone(), x.name.clone(), x.apps.clone())).collect::<Vec<_>>());
        let only_gains = structural(&next) == structural(&prev);
        let mut msg = String::new();
        if only_gains {
            self.backend.gains_changed(&self.cfg);
        } else {
            let names_changed = next.channels.iter().zip(prev.channels.iter()).any(|(a, b)| a.name != b.name);
            match self.backend.apply(&next, &prev, settings) {
                Ok(()) => self.shared.set_error(None),
                Err(e) => {
                    self.shared.set_error(Some(e.clone()));
                    msg = e;
                }
            }
            if next.enabled != prev.enabled && msg.is_empty() {
                msg = if next.enabled { "Virtual audio devices on.".into() } else { "Virtual audio devices off.".into() };
            } else if names_changed && msg.is_empty() && self.backend.needs_drivers() {
                msg = "Name saved. Use “Apply names in Windows” to rename the devices too.".into();
            }
        }
        self.cfg.save(settings);
        settings.save();
        self.refresh_endpoints(true);
        self.auto_assign();
        (true, msg)
    }

    /// Called when the app quits: put the default devices back.
    pub fn shutdown(&mut self, settings: &mut Settings) {
        if self.cfg.enabled {
            let off = Config { enabled: false, ..self.cfg.clone() };
            let _ = self.backend.apply(&off, &self.cfg.clone(), settings);
        }
    }
}

/// Unpacks a zip into a fresh folder next to it (for the VB-Audio driver packs).
#[cfg(any(windows, test))]
pub fn extract_zip(zip_path: &std::path::Path) -> Result<std::path::PathBuf, String> {
    let file = std::fs::File::open(zip_path).map_err(|e| format!("Can't open {}: {e}", zip_path.display()))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("That isn't a valid zip: {e}"))?;
    let dir = std::env::temp_dir().join(format!("RazerLite-{}", zip_path.file_stem().and_then(|s| s.to_str()).unwrap_or("zip")));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    for i in 0..archive.len() {
        let mut f = archive.by_index(i).map_err(|e| e.to_string())?;
        let Some(rel) = f.enclosed_name() else { continue }; // skips "../" tricks
        let out = dir.join(rel);
        if f.is_dir() {
            let _ = std::fs::create_dir_all(&out);
            continue;
        }
        if let Some(p) = out.parent() {
            let _ = std::fs::create_dir_all(p);
        }
        let mut w = std::fs::File::create(&out).map_err(|e| e.to_string())?;
        std::io::copy(&mut f, &mut w).map_err(|e| e.to_string())?;
    }
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> Config {
        let ch = |n: &str| Channel { name: n.into(), endpoint: String::new(), volume: 100, muted: false, apps: vec![] };
        Config { enabled: true, channels: [ch("Game"), ch("Chat"), ch("Media")], output: String::new(), chatmix: 0, set_defaults: true }
    }

    #[test]
    fn chatmix_and_volume() {
        let mut c = cfg();
        assert_eq!(c.gains(), [1.0, 1.0, 1.0]);
        c.chatmix = 100;
        assert_eq!(c.gains(), [0.0, 1.0, 1.0]);
        c.chatmix = -50;
        assert_eq!(c.gains(), [1.0, 0.5, 1.0]);
        c.chatmix = 0;
        c.channels[2].volume = 50;
        c.channels[1].muted = true;
        let g = c.gains();
        assert!((g[2] - 0.25).abs() < 1e-6 && g[1] == 0.0);
    }

    #[test]
    fn mixer_mixes_and_bounds_latency() {
        let mut m = Mixer::new(100);
        m.push(0, &[0.5; 40]); // 20 frames game
        m.push(1, &[0.25; 20]); // 10 frames chat
        let mut out = Vec::new();
        let peaks = m.mix(20, [1.0, 1.0, 0.0], &mut out);
        assert_eq!(out.len(), 40);
        assert!((out[0] - 0.75).abs() < 1e-6); // both
        assert!((out[39] - 0.5).abs() < 1e-6); // chat ran out: game only
        assert_eq!(peaks, [0.5, 0.25, 0.0]);
        m.push(0, &vec![0.1; 1000]);
        assert_eq!(m.queues[0].len(), 200); // at most max_frames frames kept
    }

    #[test]
    fn unpacks_zips_safely() {
        use std::io::Write;
        let path = std::env::temp_dir().join("razerlite-test.zip");
        {
            let mut z = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
            let o = zip::write::SimpleFileOptions::default();
            z.start_file("pack/VBCABLE_Setup_x64.exe", o).unwrap();
            z.write_all(b"MZ").unwrap();
            z.start_file("../evil.txt", o).unwrap();
            z.write_all(b"no").unwrap();
            z.finish().unwrap();
        }
        let dir = extract_zip(&path).unwrap();
        assert_eq!(std::fs::read(dir.join("pack/VBCABLE_Setup_x64.exe")).unwrap(), b"MZ");
        assert!(!dir.parent().unwrap().join("evil.txt").exists());
    }

    #[test]
    fn settings_round_trip() {
        let mut s = Settings::default();
        let mut c = cfg();
        c.channels[1].name = "Discord".into();
        c.channels[1].apps = vec!["discord.exe".into(), "zoom.exe".into()];
        c.chatmix = 30;
        c.save(&mut s);
        assert_eq!(Config::load(&s), c);
    }
}
