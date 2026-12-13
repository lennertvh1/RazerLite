//! Owns all devices. Everything that touches hardware runs on one worker thread, in order;
//! the UI and the button hook only post work to it.

use crate::devices::{self, Device, Params, Zone};
use crate::fractal::{self, ScapeDev};
use crate::via::{self, ViaDev};
use crate::input::{self, ActionKind, KeyCombo, MouseBtn};
use crate::report::RazerRgb;
use crate::settings::{self, Settings};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, RwLock};
use std::thread;
use std::time::{Duration, Instant};

pub const MIN_DPI: u32 = 100;

type Job = Box<dyn FnOnce(&mut Controller) + Send>;

/// Handle to the worker thread.
#[derive(Clone)]
pub struct Engine {
    tx: Sender<Job>,
}

impl Engine {
    pub fn post(&self, f: impl FnOnce(&mut Controller) + Send + 'static) {
        let _ = self.tx.send(Box::new(f));
    }

    pub fn call<R: Send + 'static>(&self, f: impl FnOnce(&mut Controller) -> R + Send + 'static) -> Option<R> {
        let (rtx, rrx) = channel();
        self.post(move |c| {
            let _ = rtx.send(f(c));
        });
        rrx.recv_timeout(Duration::from_secs(15)).ok()
    }
}

/// Hooks the controller uses to reach the app (tray, autostart, on-screen badge, updater).
pub struct Host {
    pub flash: Box<dyn Fn(String) + Send>,
    pub tray_text: Box<dyn Fn(String) + Send>,
    pub get_autostart: Box<dyn Fn() -> bool + Send>,
    pub set_autostart: Box<dyn Fn(bool) -> Result<(), String> + Send>,
    pub hook_active: Box<dyn Fn() -> bool + Send>,
    pub update_state: Box<dyn Fn() -> Option<Value> + Send>,
    pub update_check: Box<dyn Fn(bool) -> (bool, String) + Send>,
    pub update_install: Box<dyn Fn() -> Result<String, String> + Send>,
}

#[derive(Clone)]
struct ZoneState {
    effect: String,
    color1: String,
    color2: String,
    variant: String,
    speed: u32,
    direction: u32,
    brightness: i32,
}

struct Slot {
    dev: Box<dyn Device>,
    responsive: bool,
    firmware: Option<String>,
    battery: i32,
    charging: i32,
    dpi: u32,
    active: u32,
    polling: u32,
    idle: i32,
    stages: Vec<u32>,
    zones: Vec<Zone>,
    zone_states: HashMap<String, ZoneState>,
    last_live: Option<Instant>,
}

impl Slot {
    fn ready(&self) -> bool {
        self.responsive && !self.dev.broken()
    }
    fn pid_key(&self) -> String {
        format!("dev.{:04X}", self.dev.spec().pid)
    }
}

/// Non-Razer devices: Keychron (VIA) keyboards and the Fractal Scape headset.
enum OtherDev {
    Via(ViaDev),
    Scape(ScapeDev),
}

struct OtherSlot {
    dev: OtherDev,
    responsive: bool,
    vid: u16,
    pid: u16,
    name: String,
    brand: &'static str,
}

impl OtherSlot {
    fn key(&self) -> &str {
        match &self.dev {
            OtherDev::Via(v) => v.key(),
            OtherDev::Scape(s) => s.key(),
        }
    }
    fn broken(&self) -> bool {
        match &self.dev {
            OtherDev::Via(v) => v.broken(),
            OtherDev::Scape(s) => s.broken(),
        }
    }
    fn refresh(&mut self) {
        self.responsive = match &mut self.dev {
            OtherDev::Via(v) => v.refresh(),
            OtherDev::Scape(s) => s.refresh() && s.state.connected,
        };
    }
    fn json(&self) -> Value {
        let (typ, connection, battery, firmware) = match &self.dev {
            OtherDev::Via(v) => ("keyboard", "Wired".to_string(), -1, v.firmware.clone()),
            OtherDev::Scape(s) => (
                "headset",
                if s.via_dongle { "Wireless · 2.4 GHz".to_string() } else { "Wired".to_string() },
                if s.state.connected { s.state.battery } else { -1 },
                s.firmware.clone(),
            ),
        };
        let mut j = json!({
            "key": self.key(), "name": self.name, "brand": self.brand, "type": typ, "connection": connection,
            "pid": format!("{:04X}", self.pid), "vid": format!("{:04X}", self.vid), "responsive": self.responsive, "firmware": firmware,
            "battery": battery, "charging": false,
            "caps": { "dpi": false, "dpiMax": 0, "stages": false, "polling": false, "pollRates": [], "idle": false, "battery": typ == "headset" },
            "dpi": 0, "stages": [], "activeStage": 1, "polling": 0, "idleSeconds": -1, "zones": [],
        });
        match &self.dev {
            OtherDev::Via(v) => j["via"] = v.json(),
            OtherDev::Scape(s) => j["headset"] = s.json(),
        }
        j
    }
}

fn other_key(prefix: &str, pid: u16, path: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut h);
    format!("{prefix}{pid:04X}@{:08X}", h.finish() as u32)
}

/// What the button hook needs, readable without waiting for the worker.
#[derive(Clone, Default)]
pub struct ButtonMap {
    pub actions: HashMap<MouseBtn, ActionKind>,
    pub combos: HashMap<MouseBtn, KeyCombo>,
}

pub struct Controller {
    cfg: Settings,
    audio: Option<crate::audio::Manager>,
    demo: bool,
    host: Host,
    hid: Option<hidapi::HidApi>,
    slots: Vec<Slot>,
    others: Vec<OtherSlot>,
    others_live: Option<std::time::Instant>,
    unsupported: Vec<String>,
    error: Option<String>,
    last_paths: String,
    tick: u64,
    pub buttons: Arc<RwLock<ButtonMap>>,
    sniper_dpi: u32,
    sniper_restore: Option<u32>,
}

pub fn start(demo: bool, host: Host, buttons: Arc<RwLock<ButtonMap>>) -> Engine {
    let (tx, rx) = channel::<Job>();
    let engine = Engine { tx };
    thread::Builder::new()
        .name("device".into())
        .spawn(move || {
            let mut c = Controller {
                cfg: Settings::load(),
                audio: None,
                demo,
                host,
                hid: None,
                slots: Vec::new(),
                others: Vec::new(),
                others_live: None,
                unsupported: Vec::new(),
                error: None,
                last_paths: String::new(),
                tick: 0,
                buttons,
                sniper_dpi: 400,
                sniper_restore: None,
            };
            c.load_buttons();
            // In demo mode the audio settings are kept in memory only.
            let mut scratch = Settings::default();
            c.audio = Some(crate::audio::Manager::new(if demo { &mut scratch } else { &mut c.cfg }, demo));
            c.discover();
            for job in rx {
                job(&mut c);
            }
        })
        .expect("device thread");
    let ticker = engine.clone();
    thread::spawn(move || loop {
        thread::sleep(Duration::from_secs(3));
        ticker.post(|c| c.on_tick());
    });
    engine
}

fn hex_ok(s: &str) -> bool {
    s.len() == 6 && s.chars().all(|c| c.is_ascii_hexdigit())
}

impl Controller {
    // ------------------------------------------------------------ discovery
    fn hid(&mut self) -> Option<&mut hidapi::HidApi> {
        if self.hid.is_none() {
            match hidapi::HidApi::new() {
                Ok(mut api) => {
                    #[cfg(target_os = "macos")]
                    api.set_open_exclusive(false); // never seize the mouse from macOS
                    let _ = &mut api;
                    self.hid = Some(api);
                }
                Err(e) => self.error = Some(format!("Can't start HID access: {e}")),
            }
        }
        if let Some(api) = self.hid.as_mut() {
            let _ = api.refresh_devices();
        }
        self.hid.as_mut()
    }

    fn path_set(&mut self) -> String {
        if self.demo {
            return "demo".into();
        }
        let Some(api) = self.hid() else { return String::new() };
        let mut paths: Vec<String> = api
            .device_list()
            .filter(|d| [devices::RAZER_VID, via::KEYCHRON_VID, fractal::FRACTAL_VID].contains(&d.vendor_id()))
            .map(|d| d.path().to_string_lossy().into_owned())
            .collect();
        paths.sort();
        paths.join("|")
    }

    fn discover(&mut self) {
        self.slots.clear();
        self.others.clear();
        self.unsupported.clear();
        self.error = None;
        let mut found: Vec<Box<dyn Device>> = Vec::new();
        if self.demo {
            found = devices::DemoDev::create();
            self.unsupported.push("Razer Kraken V3 · Kraken headsets use a different protocol that RazerLite does not speak yet.".into());
            if let Some(def) = via::db().get(&(0x3434, 0x0250)).or_else(|| via::db().values().filter(|d| d.name.starts_with("Keychron V6")).min_by_key(|d| d.pid)).cloned() {
                self.others.push(OtherSlot {
                    name: def.name.clone(),
                    vid: def.vid,
                    pid: def.pid,
                    brand: "Keychron",
                    dev: OtherDev::Via(ViaDev::new(
                        Box::new(via::DemoVia::with_matrix(def.rows.unwrap_or(6) as usize, def.cols.unwrap_or(21) as usize)),
                        def,
                        "DEMO-VIA".into(),
                    )),
                    responsive: false,
                });
            }
            self.others.push(OtherSlot {
                name: "Fractal Design Scape".into(),
                vid: fractal::FRACTAL_VID,
                pid: fractal::DONGLE_PID,
                brand: "Fractal Design",
                dev: OtherDev::Scape(ScapeDev::new(Box::new(fractal::DemoScape::new()), "DEMO-SCAPE".into(), true)),
                responsive: false,
            });
        } else if self.hid().is_some() {
            let api = self.hid.take().expect("hid");
            self.discover_others(&api);
            let mut by_pid: HashMap<u16, Vec<hidapi::DeviceInfo>> = HashMap::new();
            for d in api.device_list().filter(|d| d.vendor_id() == devices::RAZER_VID) {
                by_pid.entry(d.product_id()).or_default().push(d.clone());
            }
            let mut permission_denied = false;
            for (pid, infos) in by_pid {
                let spec = devices::db().get(&pid).cloned();
                let Some(spec) = spec.filter(|s| s.unsupported.is_none()) else {
                    let name = devices::db().get(&pid).map(|s| s.name.clone()).unwrap_or(format!("Razer device 1532:{pid:04X}"));
                    let why = devices::db().get(&pid).and_then(|s| s.unsupported.clone()).unwrap_or("not in the device list".into());
                    self.unsupported.push(format!("{name} · {why}"));
                    continue;
                };
                let mut fallback: Option<Box<dyn Device>> = None;
                let mut ok = false;
                for info in &infos {
                    let path = info.path().to_owned();
                    let bluetooth = matches!(info.bus_type(), hidapi::BusType::Bluetooth);
                    match api.open_path(&path) {
                        Ok(h) => {
                            let mut d: Box<dyn Device> = Box::new(devices::HidDev::new(h, spec.clone(), path.to_string_lossy().into_owned(), bluetooth));
                            if d.probe() {
                                found.push(d);
                                ok = true;
                                break;
                            }
                            if fallback.is_none() {
                                fallback = Some(d);
                            }
                        }
                        Err(e) => {
                            let msg = e.to_string().to_lowercase();
                            if msg.contains("permission") || msg.contains("access") || msg.contains("not permitted") {
                                permission_denied = true;
                            }
                        }
                    }
                }
                if !ok {
                    if let Some(d) = fallback {
                        found.push(d); // present but asleep / not answering
                    }
                }
            }
            if permission_denied && found.is_empty() && self.others.is_empty() {
                self.error = Some(permission_hint());
            }
            self.hid = Some(api);
        }

        // The same device can show up twice (cable + dongle). Keep the one that answers, prefer wired.
        let mut groups: HashMap<String, Vec<(Box<dyn Device>, bool)>> = HashMap::new();
        for mut d in found {
            let ok = d.probe();
            groups.entry(d.spec().name.clone()).or_default().push((d, ok));
        }
        for (_, mut g) in groups {
            g.sort_by_key(|(d, ok)| (!ok, conn_rank(&d.connection())));
            let (dev, responsive) = g.remove(0);
            let zones = devices::zones(dev.spec());
            let mut slot = Slot {
                dev,
                responsive,
                firmware: None,
                battery: -1,
                charging: -1,
                dpi: 0,
                active: 1,
                polling: 0,
                idle: -1,
                stages: Vec::new(),
                zones,
                zone_states: HashMap::new(),
                last_live: None,
            };
            self.load_zone_states(&mut slot);
            if slot.responsive {
                self.on_connected(&mut slot);
            }
            self.slots.push(slot);
        }
        for o in self.others.iter_mut() {
            o.refresh();
        }
        self.slots.sort_by(|a, b| (type_rank(&a.dev.spec().typ), &a.dev.spec().name).cmp(&(type_rank(&b.dev.spec().typ), &b.dev.spec().name)));
        settings::log(&format!(
            "devices: {}",
            self.slots.iter().map(|s| format!("{} {:04X}{}", s.dev.spec().name, s.dev.spec().pid, if s.responsive { "" } else { " (asleep)" })).collect::<Vec<_>>().join(", ")
        ));
        self.last_paths = self.path_set();
        self.update_tray();
    }

    fn discover_others(&mut self, api: &hidapi::HidApi) {
        let mut seen_scape = false;
        // Keychrons without a VIA connection: say why instead of silently skipping them.
        let kc: Vec<_> = api.device_list().filter(|d| d.vendor_id() == via::KEYCHRON_VID).collect();
        let mut pids: Vec<u16> = kc.iter().map(|d| d.product_id()).collect();
        pids.sort();
        pids.dedup();
        for pid in pids {
            let has_raw = kc.iter().any(|d| d.product_id() == pid && d.usage_page() == via::RAW_USAGE_PAGE && d.usage() == via::RAW_USAGE);
            if !has_raw {
                let name = kc.iter().find(|d| d.product_id() == pid).and_then(|d| d.product_string()).unwrap_or("Keychron keyboard");
                self.unsupported.push(format!(
                    "{name} (3434:{pid:04X}) · no VIA connection: connect the keyboard with its USB cable (VIA doesn't work over Bluetooth), or update it to Keychron's QMK firmware"
                ));
            }
        }
        for d in api.device_list() {
            let path = d.path().to_string_lossy().into_owned();
            if d.vendor_id() == via::KEYCHRON_VID && d.usage_page() == via::RAW_USAGE_PAGE && d.usage() == via::RAW_USAGE {
                match via::db().get(&(d.vendor_id(), d.product_id())).cloned() {
                    Some(def) => match api.open_path(d.path()) {
                        Ok(h) => self.others.push(OtherSlot {
                            name: def.name.clone(),
                            vid: def.vid,
                            pid: def.pid,
                            brand: "Keychron",
                            dev: OtherDev::Via(ViaDev::new(Box::new(h), def, other_key("VIA", d.product_id(), &path))),
                            responsive: false,
                        }),
                        Err(e) => settings::log(&format!("keychron open failed: {e}")),
                    },
                    None => self.unsupported.push(format!(
                        "{} (3434:{:04X})",
                        d.product_string().unwrap_or("Keychron keyboard"),
                        d.product_id()
                    ) + " · this model (or its wireless receiver) isn't in the VIA list yet; connect the keyboard itself with its USB cable"),
                }
            }
            if d.vendor_id() == fractal::FRACTAL_VID
                && d.usage_page() == fractal::USAGE_PAGE
                && d.usage() == fractal::USAGE
                && (d.product_id() == fractal::HEADSET_PID || d.product_id() == fractal::DONGLE_PID)
                && !seen_scape
            {
                if let Ok(h) = api.open_path(d.path()) {
                    seen_scape = true;
                    let dongle = d.product_id() == fractal::DONGLE_PID;
                    self.others.push(OtherSlot {
                        name: "Fractal Design Scape".into(),
                        vid: d.vendor_id(),
                        pid: d.product_id(),
                        brand: "Fractal Design",
                        dev: OtherDev::Scape(ScapeDev::new(Box::new(h), other_key("FD", d.product_id(), &path), dongle)),
                        responsive: false,
                    });
                }
            }
        }
    }

    fn on_connected(&mut self, s: &mut Slot) {
        if self.cfg.get_bool("opt.reapply", true) {
            self.reapply(s);
        }
        refresh_all(s);
    }

    fn reapply(&self, s: &mut Slot) {
        let k = s.pid_key();
        let d = self.cfg.get_int(&format!("{k}.dpi"), 0) as u32;
        if d >= MIN_DPI && s.dev.spec().dpi_supported() {
            devices::set_dpi(s.dev.as_mut(), d);
        }
        let p = self.cfg.get_int(&format!("{k}.poll"), 0) as u32;
        if p > 0 && s.dev.spec().can_write("poll_rate") {
            devices::set_polling(s.dev.as_mut(), p);
        }
        for z in s.zones.clone() {
            if !self.cfg.get_bool(&format!("{k}.zone.{}.set", z.id), false) {
                continue;
            }
            let zs = s.zone_states[&z.id].clone();
            if zs.brightness >= 0 && z.brightness_attr.is_some() {
                devices::set_brightness(s.dev.as_mut(), &z, zs.brightness as u32);
            }
            if z.effects.contains(&zs.effect) {
                apply_effect(s, &z, &zs);
            }
        }
    }

    fn on_tick(&mut self) {
        self.tick += 1;
        if self.tick % 2 == 0 {
            let ps = self.path_set();
            if ps != self.last_paths || self.slots.iter().any(|s| s.dev.broken()) || self.others.iter().any(|o| o.broken()) {
                self.discover();
                return;
            }
        }
        let reapply = self.cfg.get_bool("opt.reapply", true);
        let mut changed = false;
        for i in 0..self.slots.len() {
            let mut s = std::mem::replace(&mut self.slots[i], placeholder());
            if !s.responsive {
                if s.dev.probe() {
                    s.responsive = true;
                    if reapply {
                        self.reapply(&mut s);
                    }
                    refresh_all(&mut s);
                    changed = true;
                }
            } else if self.tick % 20 == 0 {
                refresh_battery(&mut s);
            }
            self.slots[i] = s;
        }
        for o in self.others.iter_mut() {
            // Headsets: every 3 s while off (so turning one on shows up right away), every ~15 s once connected.
            if matches!(o.dev, OtherDev::Scape(_)) && (!o.responsive || self.tick % 5 == 0) {
                let was = o.responsive;
                o.refresh();
                if o.responsive != was {
                    settings::log(&format!("{} {}", o.name, if o.responsive { "connected" } else { "disconnected" }));
                }
            }
        }
        if changed || self.tick % 20 == 0 {
            self.update_tray();
        }
    }

    fn update_tray(&self) {
        let text = match self.slots.iter().find(|s| s.ready() && s.battery >= 0) {
            Some(m) => format!("RazerLite · {} · {}%{}", m.dev.spec().name, m.battery, if m.charging == 1 { " charging" } else { "" }),
            None if self.slots.is_empty() && self.others.is_empty() => "RazerLite · no devices".into(),
            None => {
                let n = self.slots.len() + self.others.len();
                format!("RazerLite · {n} device{}", if n == 1 { "" } else { "s" })
            }
        };
        (self.host.tray_text)(text);
    }

    // ------------------------------------------------------------ lighting state (persisted per PID)
    fn load_zone_states(&self, s: &mut Slot) {
        let k = format!("{}.zone.", s.pid_key());
        for z in &s.zones {
            let p = format!("{k}{}.", z.id);
            let default_effect = if z.effects.iter().any(|e| e == "static") { "static".to_string() } else { z.effects.first().cloned().unwrap_or("static".into()) };
            s.zone_states.insert(
                z.id.clone(),
                ZoneState {
                    effect: self.cfg.get(&format!("{p}effect"), &default_effect),
                    color1: self.cfg.get(&format!("{p}c1"), "44D62C"),
                    color2: self.cfg.get(&format!("{p}c2"), "00A8FF"),
                    variant: self.cfg.get(&format!("{p}variant"), "single"),
                    speed: self.cfg.get_int(&format!("{p}speed"), 2) as u32,
                    direction: self.cfg.get_int(&format!("{p}dir"), 1) as u32,
                    brightness: self.cfg.get_int(&format!("{p}bright"), -1) as i32,
                },
            );
        }
    }

    fn save_zone_state(&mut self, pid_key: &str, zone_id: &str, zs: &ZoneState) {
        let p = format!("{pid_key}.zone.{zone_id}.");
        self.cfg.set_bool(&format!("{p}set"), true);
        self.cfg.set(&format!("{p}effect"), &zs.effect);
        self.cfg.set(&format!("{p}c1"), &zs.color1);
        self.cfg.set(&format!("{p}c2"), &zs.color2);
        self.cfg.set(&format!("{p}variant"), &zs.variant);
        self.cfg.set(&format!("{p}speed"), zs.speed);
        self.cfg.set(&format!("{p}dir"), zs.direction);
        if zs.brightness >= 0 {
            self.cfg.set(&format!("{p}bright"), zs.brightness);
        }
        self.cfg.save();
    }

    // ------------------------------------------------------------ state for the UI
    pub fn state(&mut self) -> Value {
        for s in self.slots.iter_mut() {
            refresh_live(s, false);
        }
        // While the window is open, keep the headset in sync with its own buttons (EQ, mute, lighting).
        if self.others_live.map_or(true, |t| t.elapsed() > std::time::Duration::from_millis(1800)) {
            self.others_live = Some(std::time::Instant::now());
            for o in self.others.iter_mut().filter(|o| o.responsive && matches!(o.dev, OtherDev::Scape(_))) {
                o.refresh();
            }
        }
        let devices: Vec<Value> = self
            .slots
            .iter()
            .map(|s| {
                let spec = s.dev.spec();
                let zones: Vec<Value> = s
                    .zones
                    .iter()
                    .map(|z| {
                        let zs = &s.zone_states[&z.id];
                        json!({
                            "id": z.id, "label": z.label, "effects": z.effects, "hasBrightness": z.brightness_attr.is_some(),
                            "brightness": zs.brightness, "effect": zs.effect, "color1": zs.color1, "color2": zs.color2,
                            "variant": zs.variant, "speed": zs.speed, "direction": zs.direction,
                        })
                    })
                    .collect();
                json!({
                    "key": s.dev.key(), "name": spec.name, "type": spec.typ, "connection": s.dev.connection(),
                    "pid": format!("{:04X}", spec.pid), "vid": "1532", "responsive": s.ready(), "firmware": s.firmware,
                    "battery": s.battery, "charging": s.charging == 1,
                    "caps": {
                        "dpi": spec.dpi_supported(), "dpiMax": if spec.dpi_max > 0 { spec.dpi_max } else { 30000 },
                        "stages": spec.can_read("dpi_stages") && spec.can_write("dpi_stages"),
                        "polling": spec.can_write("poll_rate"), "pollRates": spec.poll_rates(),
                        "idle": spec.can_write("device_idle_time"), "battery": spec.can_read("charge_level"),
                    },
                    "dpi": s.dpi, "stages": s.stages, "activeStage": s.active, "polling": s.polling,
                    "idleSeconds": s.idle, "zones": zones,
                })
            })
            .collect();

        let mut devices = devices;
        devices.extend(self.others.iter().map(|o| o.json()));
        let map = self.buttons.read().map(|b| b.clone()).unwrap_or_default();
        let mut btns = Map::new();
        for b in MouseBtn::ALL {
            let action = map.actions.get(&b).copied().unwrap_or(ActionKind::Default);
            let keys = map.combos.get(&b).map(|c| c.to_string()).unwrap_or_default();
            btns.insert(b.name().into(), json!({ "action": action.name(), "keys": keys }));
        }
        let mut st = json!({
            "version": crate::version(), "demo": self.demo, "error": self.error, "platform": std::env::consts::OS,
            "devices": devices, "unsupported": self.unsupported,
            "buttons": btns, "sniperDpi": self.sniper_dpi,
            "autostart": (self.host.get_autostart)(), "reapply": self.cfg.get_bool("opt.reapply", true),
            "autoUpdate": self.cfg.get_bool("opt.autoupdate", true), "devChannel": self.cfg.get_bool("opt.devchannel", false),
            "hookActive": (self.host.hook_active)(), "hookProblem": input::hook_problem(),
        });
        if let Some(u) = (self.host.update_state)() {
            st["update"] = u;
        }
        if let Some(a) = self.audio.as_mut() {
            st["audio"] = a.state_json();
            // Mark the device the mix plays on, so its page can say so.
            if let Some(list) = st["devices"].as_array_mut() {
                for d in list {
                    let hex = |k: &str| d.get(k).and_then(Value::as_str).and_then(|x| u16::from_str_radix(x, 16).ok());
                    if let (Some(v), Some(p)) = (hex("vid"), hex("pid")) {
                        d["audioLinked"] = json!(a.linked(v, p));
                    }
                }
            }
        }
        st
    }

    /// The app is quitting: give the default audio devices back.
    pub fn shutdown(&mut self) {
        let demo = self.demo;
        if let Some(a) = self.audio.as_mut() {
            if !demo {
                a.shutdown(&mut self.cfg);
                self.cfg.save();
            }
        }
    }

    // ------------------------------------------------------------ API
    pub fn handle(&mut self, path: &str, body: &Value) -> (bool, String) {
        let b = |k: &str| body.get(k).and_then(Value::as_bool);
        let i = |k: &str| body.get(k).and_then(Value::as_i64).unwrap_or(0);
        let s_ = |k: &str| body.get(k).and_then(Value::as_str).map(str::to_string);
        if path.starts_with("audio") {
            let mut scratch = Settings::default();
            let demo = self.demo;
            let Some(a) = self.audio.as_mut() else { return (false, "Audio isn't available.".into()) };
            return a.handle(path, body, if demo { &mut scratch } else { &mut self.cfg });
        }
        match path {
            "reconnect" => {
                self.discover();
                return if self.slots.is_empty() && self.others.is_empty() {
                    (false, self.error.clone().unwrap_or("No supported Razer devices found.".into()))
                } else {
                    {
                        let n = self.slots.len() + self.others.len();
                        (true, format!("Found {n} device{}.", if n == 1 { "" } else { "s" }))
                    }
                };
            }
            "options" => {
                if let Some(v) = b("autostart") {
                    if let Err(e) = (self.host.set_autostart)(v) {
                        return (false, format!("Couldn't change autostart: {e}"));
                    }
                }
                if let Some(v) = b("reapply") {
                    self.cfg.set_bool("opt.reapply", v);
                }
                if let Some(v) = b("autoUpdate") {
                    self.cfg.set_bool("opt.autoupdate", v);
                }
                if let Some(v) = b("devChannel") {
                    self.cfg.set_bool("opt.devchannel", v);
                    self.cfg.save();
                    let _ = (self.host.update_check)(v);
                    return (true, if v { "Development builds on.".into() } else { "Back on stable releases.".into() });
                }
                self.cfg.save();
                return (true, "Saved.".into());
            }
            "buttons" => return self.save_buttons(body),
            "update/check" => return (self.host.update_check)(self.cfg.get_bool("opt.devchannel", false)),
            "fix-permissions" => return self.fix_permissions(),
            "update/install" => {
                return match (self.host.update_install)() {
                    Ok(m) => (true, m),
                    Err(e) => (false, e),
                }
            }
            _ => {}
        }

        let key = s_("device").unwrap_or_default();
        if let Some(o) = self.others.iter_mut().find(|o| o.key() == key) {
            let r = match (&mut o.dev, path) {
                (OtherDev::Via(v), "via") => {
                    let name = s_("name").unwrap_or_default();
                    let save = b("save").unwrap_or(true);
                    v.set(&name, body.get("value").unwrap_or(&Value::Null), save)
                }
                (OtherDev::Via(v), "via-key") => {
                    let n = |k: &str| body.get(k).and_then(Value::as_u64).unwrap_or(0);
                    v.set_key(n("layer") as u8, n("row") as u8, n("col") as u8, n("code") as u16)
                }
                (OtherDev::Via(v), "via-encoder") => {
                    let n = |k: &str| body.get(k).and_then(Value::as_u64).unwrap_or(0);
                    v.set_encoder(n("layer") as u8, n("id") as u8, n("dir") as u8, n("code") as u16)
                }
                (OtherDev::Via(v), "via-macros") => {
                    let macros: Vec<Vec<u8>> = body.get("macros").cloned().and_then(|m| serde_json::from_value(m).ok()).unwrap_or_default();
                    v.set_macros(macros)
                }
                (OtherDev::Via(v), "via-keychron") => v.set_keychron(&s_("setting").unwrap_or_default(), body.get("value").unwrap_or(&Value::Null)),
                (OtherDev::Via(v), "via-reload") => {
                    v.load_all();
                    (true, "Read the keyboard again.".into())
                }
                (OtherDev::Scape(sd), "headset") => sd.set(&s_("setting").unwrap_or_default(), body.get("value").unwrap_or(&Value::Null)),
                _ => (false, "Unknown request for this device.".into()),
            };
            return r;
        }
        let Some(idx) = self.slots.iter().position(|s| s.dev.key() == key) else {
            return (false, "That device isn't connected anymore.".into());
        };
        if !self.slots[idx].ready() {
            return (false, format!("{} isn't responding.", self.slots[idx].dev.spec().name));
        }
        let pid_key = self.slots[idx].pid_key();
        let dpi_max = { let m = self.slots[idx].dev.spec().dpi_max; if m > 0 { m } else { 30000 } };
        let clamp_dpi = |v: i64| (v.max(MIN_DPI as i64) as u32).min(dpi_max);

        match path {
            "dpi" => {
                let v = clamp_dpi(i("dpi"));
                let s = &mut self.slots[idx];
                if !devices::set_dpi(s.dev.as_mut(), v) {
                    return (false, format!("Couldn't set DPI: {}.", s.dev.status_text()));
                }
                let d = devices::get_dpi(s.dev.as_mut());
                s.dpi = if d > 0 { d } else { v };
                let dpi = s.dpi;
                self.cfg.set(&format!("{pid_key}.dpi"), dpi);
                self.cfg.save();
                (true, format!("DPI set to {}.", fmt_num(dpi)))
            }
            "stages" => {
                let list: Vec<u32> = body.get("stages").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_i64).map(clamp_dpi).collect()).unwrap_or_default();
                if list.is_empty() || list.len() > 5 {
                    return (false, "Use 1 to 5 stages.".into());
                }
                let active = (i("active").max(1) as u32).min(list.len() as u32);
                let s = &mut self.slots[idx];
                if !devices::set_stages(s.dev.as_mut(), &list, active) {
                    return (false, format!("Couldn't save the stages: {}.", s.dev.status_text()));
                }
                devices::set_dpi(s.dev.as_mut(), list[active as usize - 1]);
                refresh_live(s, true);
                let typ = s.dev.spec().typ.clone();
                self.cfg.set(&format!("{pid_key}.dpi"), list[active as usize - 1]);
                self.cfg.save();
                if body.get("activateOnly").is_some() {
                    (true, format!("Stage {active} is active ({} DPI).", fmt_num(list[active as usize - 1])))
                } else {
                    (true, format!("{} DPI stages saved to the {typ}.", list.len()))
                }
            }
            "polling" => {
                let hz = i("hz") as u32;
                let s = &mut self.slots[idx];
                devices::set_polling(s.dev.as_mut(), hz);
                thread::sleep(Duration::from_millis(120));
                s.polling = devices::get_polling(s.dev.as_mut());
                let now = s.polling;
                let readable = s.dev.spec().can_read("poll_rate");
                if now == hz || (now == 0 && !readable) {
                    self.cfg.set(&format!("{pid_key}.poll"), hz);
                    self.cfg.save();
                    (true, format!("Polling rate is now {} Hz.", fmt_num(hz)))
                } else {
                    let was = if now > 0 { format!("{} Hz", fmt_num(now)) } else { "an unknown rate".into() };
                    (false, format!("The device stayed at {was}. {} Hz isn't available on this connection.", fmt_num(hz)))
                }
            }
            "idle" => {
                let sec = (i("seconds").clamp(60, 900)) as u32;
                let s = &mut self.slots[idx];
                if !devices::set_idle(s.dev.as_mut(), sec) {
                    return (false, format!("Couldn't set the sleep timer: {}.", s.dev.status_text()));
                }
                s.idle = devices::get_idle(s.dev.as_mut());
                (true, format!("{} sleeps after {} min of inactivity.", s.dev.spec().name, sec / 60))
            }
            "lighting" => {
                let zid = s_("zone").unwrap_or_default();
                let Some(z) = self.slots[idx].zones.iter().find(|z| z.id == zid).cloned() else {
                    return (false, "Unknown lighting zone.".into());
                };
                let mut zs = self.slots[idx].zone_states[&z.id].clone();
                if body.get("brightness").is_some() && z.brightness_attr.is_some() {
                    let v = i("brightness").clamp(0, 100) as u32;
                    let s = &mut self.slots[idx];
                    if !devices::set_brightness(s.dev.as_mut(), &z, v) {
                        return (false, format!("Couldn't set the brightness: {}.", s.dev.status_text()));
                    }
                    zs.brightness = v as i32;
                    s.zone_states.insert(z.id.clone(), zs.clone());
                    self.save_zone_state(&pid_key, &z.id, &zs);
                    if body.get("effect").is_none() {
                        return (true, format!("{} brightness {v}%.", z.label));
                    }
                }
                if let Some(e) = s_("effect") {
                    if !z.effects.contains(&e) {
                        return (false, "That effect isn't available here.".into());
                    }
                    zs.effect = e.clone();
                    if let Some(c) = s_("color1").map(|c| c.trim_start_matches('#').to_uppercase()).filter(|c| hex_ok(c)) {
                        zs.color1 = c;
                    }
                    if let Some(c) = s_("color2").map(|c| c.trim_start_matches('#').to_uppercase()).filter(|c| hex_ok(c)) {
                        zs.color2 = c;
                    }
                    if let Some(v) = s_("variant").filter(|v| ["single", "dual", "random"].contains(&v.as_str())) {
                        zs.variant = v;
                    }
                    if body.get("speed").is_some() {
                        zs.speed = i("speed").clamp(1, 4) as u32;
                    }
                    if body.get("direction").is_some() {
                        zs.direction = if i("direction") == 2 { 2 } else { 1 };
                    }
                    let s = &mut self.slots[idx];
                    if !apply_effect(s, &z, &zs) {
                        return (false, format!("Couldn't set the effect: {}.", s.dev.status_text()));
                    }
                    s.zone_states.insert(z.id.clone(), zs.clone());
                    self.save_zone_state(&pid_key, &z.id, &zs);
                    let label = match e.as_str() { "none" => "off", "breath" => "breathing", x => x };
                    return (true, format!("{}: {label}.", z.label));
                }
                (true, "Saved.".into())
            }
            _ => (false, "Unknown request.".into()),
        }
    }

    /// (check automatically, development channel)
    pub fn update_prefs(&self) -> (bool, bool) {
        (self.cfg.get_bool("opt.autoupdate", true), self.cfg.get_bool("opt.devchannel", false))
    }

    /// Linux without the .deb/.rpm (e.g. AppImage): install the udev rule through pkexec.
    fn fix_permissions(&mut self) -> (bool, String) {
        if !cfg!(target_os = "linux") {
            return (false, "Only needed on Linux.".into());
        }
        let rules = include_str!("../linux/70-razerlite.rules");
        let script = format!(
            "cat > /etc/udev/rules.d/70-razerlite.rules <<'RULES'\n{rules}RULES\nudevadm control --reload-rules && udevadm trigger"
        );
        let ok = std::process::Command::new("pkexec").args(["/bin/sh", "-c", &script]).status().map(|s| s.success()).unwrap_or(false);
        if !ok {
            return (false, "Permissions weren't changed (password cancelled, or pkexec is missing).".into());
        }
        std::thread::sleep(Duration::from_millis(800));
        self.discover();
        (true, "Done. Unplug and replug your Razer devices if they still don't show up; restart RazerLite for button remapping.".into())
    }

    // ------------------------------------------------------------ buttons
    fn load_buttons(&mut self) {
        let mut map = ButtonMap::default();
        for b in MouseBtn::ALL {
            map.actions.insert(b, ActionKind::parse(&self.cfg.get(&format!("btn.{}", b.name()), "Default")));
            map.combos.insert(b, KeyCombo::parse(&self.cfg.get(&format!("btn.{}.keys", b.name()), "")));
        }
        input::set_remap_active(map.actions.values().any(|a| *a != ActionKind::Default));
        if let Ok(mut w) = self.buttons.write() {
            *w = map;
        }
        self.sniper_dpi = (self.cfg.get_int("sniper.dpi", 400).clamp(100, 50000)) as u32;
    }

    fn save_buttons(&mut self, body: &Value) -> (bool, String) {
        if let Some(map) = body.get("buttons").and_then(Value::as_object) {
            for b in MouseBtn::ALL {
                let Some(e) = map.get(b.name()).and_then(Value::as_object) else { continue };
                let k = ActionKind::parse(e.get("action").and_then(Value::as_str).unwrap_or(""));
                let keys = KeyCombo::parse(e.get("keys").and_then(Value::as_str).unwrap_or(""));
                if k == ActionKind::KeyCombo && keys.key.is_none() {
                    return (false, format!("Press a key combination for {} first.", b.label()));
                }
                self.cfg.set(&format!("btn.{}", b.name()), k.name());
                self.cfg.set(&format!("btn.{}.keys", b.name()), keys.to_string());
            }
        }
        if let Some(v) = body.get("sniperDpi").and_then(Value::as_i64) {
            self.cfg.set("sniper.dpi", v.clamp(100, 50000));
        }
        self.cfg.save();
        self.load_buttons();
        (true, "Button mapping saved.".into())
    }

    fn primary_mouse(&mut self) -> Option<&mut Slot> {
        self.slots.iter_mut().find(|s| s.ready() && s.dev.spec().typ == "mouse" && s.dev.spec().dpi_supported())
    }

    pub fn dpi_step(&mut self, delta: i32, wrap: bool) {
        let mut msg = None;
        let mut save = None;
        if let Some(s) = self.primary_mouse() {
            match devices::get_stages(s.dev.as_mut()) {
                Some((st, active)) if !st.is_empty() => {
                    let n = st.len() as i32;
                    let mut i = active as i32 - 1 + delta;
                    i = if wrap { i.rem_euclid(n) } else { i.clamp(0, n - 1) };
                    devices::set_stages(s.dev.as_mut(), &st, i as u32 + 1);
                    devices::set_dpi(s.dev.as_mut(), st[i as usize]);
                    s.stages = st.clone();
                    s.active = i as u32 + 1;
                    s.dpi = st[i as usize];
                    save = Some((s.pid_key(), s.dpi));
                    msg = Some(format!("{} DPI  ·  {}/{}", fmt_num(s.dpi), i + 1, n));
                }
                _ => msg = Some("No DPI stages".into()),
            }
        }
        if let Some((k, d)) = save {
            self.cfg.set(&format!("{k}.dpi"), d);
            self.cfg.save();
        }
        if let Some(m) = msg {
            (self.host.flash)(m);
        }
    }

    pub fn sniper(&mut self, down: bool) {
        let sniper = self.sniper_dpi;
        let restore = self.sniper_restore;
        let mut flash = None;
        let mut new_restore = restore;
        if let Some(s) = self.primary_mouse() {
            if down {
                if restore.is_none() {
                    new_restore = Some(if s.dpi > 0 { s.dpi } else { 800 });
                    devices::set_dpi(s.dev.as_mut(), sniper);
                    flash = Some(format!("Sniper  ·  {} DPI", fmt_num(sniper)));
                }
            } else if let Some(r) = restore {
                devices::set_dpi(s.dev.as_mut(), r);
                flash = Some(format!("{} DPI", fmt_num(r)));
                new_restore = None;
            }
        }
        self.sniper_restore = new_restore;
        if let Some(f) = flash {
            (self.host.flash)(f);
        }
    }
}

// ------------------------------------------------------------ helpers

fn permission_hint() -> String {
    if cfg!(target_os = "linux") {
        "RazerLite found Razer devices but isn't allowed to talk to them. Install the .deb/.rpm package (it adds a udev rule), or use the Fix permissions button in Settings.".into()
    } else if cfg!(target_os = "macos") {
        "macOS blocked access to your Razer devices. Allow RazerLite under System Settings › Privacy & Security › Input Monitoring, then restart it.".into()
    } else {
        "RazerLite isn't allowed to talk to your Razer devices.".into()
    }
}

fn placeholder() -> Slot {
    struct Nothing(Arc<devices::Spec>);
    impl Device for Nothing {
        fn key(&self) -> String { String::new() }
        fn spec(&self) -> &Arc<devices::Spec> { &self.0 }
        fn connection(&self) -> String { String::new() }
        fn broken(&self) -> bool { true }
        fn status_text(&self) -> &'static str { "" }
        fn exec(&mut self, _: &str, _: bool, _: &Params) -> Option<[u8; 80]> { None }
    }
    let spec = devices::db().values().next().cloned().expect("device table");
    Slot {
        dev: Box::new(Nothing(spec)),
        responsive: false,
        firmware: None,
        battery: -1,
        charging: -1,
        dpi: 0,
        active: 1,
        polling: 0,
        idle: -1,
        stages: vec![],
        zones: vec![],
        zone_states: HashMap::new(),
        last_live: None,
    }
}

fn conn_rank(c: &str) -> u8 {
    if c == "Wired" { 0 } else if c.ends_with("Bluetooth") { 2 } else { 1 }
}

fn type_rank(t: &str) -> u8 {
    match t { "mouse" => 0, "keyboard" => 1, "mousemat" => 2, _ => 3 }
}

pub fn fmt_num(n: u32) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn refresh_all(s: &mut Slot) {
    if !s.ready() {
        return;
    }
    s.firmware = devices::firmware(s.dev.as_mut());
    refresh_battery(s);
    refresh_live(s, true);
    s.polling = devices::get_polling(s.dev.as_mut());
    s.idle = devices::get_idle(s.dev.as_mut());
    for z in s.zones.clone() {
        let b = devices::get_brightness(s.dev.as_mut(), &z);
        if b >= 0 {
            if let Some(zs) = s.zone_states.get_mut(&z.id) {
                zs.brightness = b;
            }
        }
    }
}

fn refresh_battery(s: &mut Slot) {
    if !s.ready() {
        return;
    }
    s.battery = devices::battery(s.dev.as_mut());
    s.charging = devices::charging(s.dev.as_mut());
}

/// DPI and the active stage can change on the device itself, so re-read them while the UI is watching.
fn refresh_live(s: &mut Slot, force: bool) {
    if !s.ready() || (!force && s.last_live.map_or(false, |t| t.elapsed() < Duration::from_millis(1500))) {
        return;
    }
    s.last_live = Some(Instant::now());
    if s.dev.spec().can_read("dpi") {
        let d = devices::get_dpi(s.dev.as_mut());
        if d > 0 {
            s.dpi = d;
        }
    }
    if let Some((st, a)) = devices::get_stages(s.dev.as_mut()) {
        s.stages = st;
        s.active = a;
    }
}

fn apply_effect(s: &mut Slot, z: &Zone, zs: &ZoneState) -> bool {
    let dirs = if s.dev.spec().wave_dirs.is_empty() { vec![1, 2] } else { s.dev.spec().wave_dirs.clone() };
    let dir = if zs.direction == 2 { *dirs.last().unwrap() } else { dirs[0] } as u32;
    let variant = if zs.effect == "breath" || zs.effect == "starlight" { Some(zs.variant.as_str()) } else { None };
    devices::set_effect(s.dev.as_mut(), z, &zs.effect, RazerRgb::parse(&zs.color1), RazerRgb::parse(&zs.color2), variant, zs.speed, dir)
}

/// Called on the hook thread: decide instantly, do the work elsewhere.
pub fn on_button(engine: &Engine, buttons: &Arc<RwLock<ButtonMap>>, b: MouseBtn, down: bool) -> bool {
    let Ok(map) = buttons.read() else { return false };
    let k = map.actions.get(&b).copied().unwrap_or(ActionKind::Default);
    match k {
        ActionKind::Default => false,
        ActionKind::Disabled => true,
        ActionKind::KeyCombo => match map.combos.get(&b) {
            Some(c) if c.key.is_some() => {
                input::send_combo(c, down);
                true
            }
            _ => false,
        },
        ActionKind::DpiCycle | ActionKind::DpiUp | ActionKind::DpiDown => {
            if down {
                let (delta, wrap) = match k { ActionKind::DpiCycle => (1, true), ActionKind::DpiUp => (1, false), _ => (-1, false) };
                engine.post(move |c| c.dpi_step(delta, wrap));
            }
            true
        }
        ActionKind::Sniper => {
            engine.post(move |c| c.sniper(down));
            true
        }
        other => {
            input::run_action(other, down);
            true
        }
    }
}
