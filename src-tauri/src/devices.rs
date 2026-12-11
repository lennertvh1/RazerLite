//! Device table (generated from OpenRazer), the recipe interpreter and the high-level operations.

use crate::chroma_ffi::{self, Args};
use crate::report::{RazerReport, RazerRgb};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::thread::sleep;
use std::time::Duration;

pub const RAZER_VID: u16 = 0x1532;

// ------------------------------------------------------------------ device table

#[derive(Deserialize, Clone, Debug)]
pub struct Step {
    #[serde(rename = "fn")]
    pub func: String,
    pub tid: u8,
    pub args: Vec<Map<String, Value>>,
}

#[derive(Deserialize)]
struct DbJson {
    recipes: Vec<Vec<Step>>,
    devices: Vec<DevJson>,
}

#[derive(Deserialize)]
struct FeatJson {
    r: Option<usize>,
    w: Option<usize>,
}

#[derive(Deserialize)]
struct DevJson {
    pid: u16,
    name: String,
    #[serde(rename = "type")]
    typ: String,
    #[serde(default)]
    link: Option<String>,
    #[serde(rename = "dpiMax", default)]
    dpi_max: Option<u32>,
    #[serde(rename = "pollRates", default)]
    poll_rates: Option<Vec<u32>>,
    #[serde(rename = "waveDirs", default)]
    wave_dirs: Option<Vec<u8>>,
    #[serde(default)]
    features: HashMap<String, FeatJson>,
    #[serde(default)]
    unsupported: Option<String>,
}

pub struct Spec {
    pub pid: u16,
    pub name: String,
    pub typ: String,
    pub link: Option<String>,
    pub dpi_max: u32,
    pub poll_rates: Option<Vec<u32>>,
    pub wave_dirs: Vec<u8>,
    pub read: HashMap<String, Vec<Step>>,
    pub write: HashMap<String, Vec<Step>>,
    pub unsupported: Option<String>,
}

fn has_builders(steps: &[Step]) -> bool {
    steps.iter().all(|s| chroma_ffi::BUILDERS.contains(&s.func.as_str()))
}

impl Spec {
    pub fn can_read(&self, a: &str) -> bool {
        self.read.get(a).map_or(false, |s| has_builders(s))
    }
    pub fn can_write(&self, a: &str) -> bool {
        self.write.get(a).map_or(false, |s| has_builders(s))
    }
    fn read_fn(&self, a: &str) -> &str {
        self.read.get(a).and_then(|s| s.last()).map_or("", |s| s.func.as_str())
    }
    /// A few 2011-2013 mice store DPI as one byte in an undocumented unit; leave those alone.
    pub fn dpi_supported(&self) -> bool {
        self.write.get("dpi").map_or(false, |w| w.iter().all(|s| !s.func.ends_with("_byte") && !s.func.contains("orochi2011")))
    }
    pub fn polling_v2(&self) -> bool {
        self.read_fn("poll_rate").ends_with("polling_rate2")
    }
    pub fn poll_rates(&self) -> Vec<u32> {
        match &self.poll_rates {
            Some(r) if !r.is_empty() => r.clone(),
            _ if self.polling_v2() => vec![125, 250, 500, 1000, 2000, 4000, 8000],
            _ => vec![125, 500, 1000],
        }
    }
    /// "Wired", "Wireless · HyperSpeed", "Wireless · Bluetooth", ...
    pub fn describe_connection(&self, bluetooth: bool) -> String {
        if bluetooth || self.link.as_deref() == Some("bluetooth") {
            return "Wireless · Bluetooth".into();
        }
        match self.link.as_deref() {
            Some("wired") => "Wired".into(),
            Some("hyperspeed") => "Wireless · HyperSpeed".into(),
            Some("hyperpolling") => "Wireless · HyperPolling".into(),
            Some("2.4ghz") => "Wireless · 2.4 GHz".into(),
            _ if self.typ == "mouse" || self.typ == "keyboard" => "Wired".into(),
            _ => "USB".into(),
        }
    }
}

static DB: OnceLock<HashMap<u16, Arc<Spec>>> = OnceLock::new();

pub fn db() -> &'static HashMap<u16, Arc<Spec>> {
    DB.get_or_init(|| {
        let raw: DbJson = serde_json::from_str(include_str!("../../src/devices.json")).expect("devices.json");
        let mut map = HashMap::new();
        for d in raw.devices {
            let mut read = HashMap::new();
            let mut write = HashMap::new();
            for (k, f) in d.features {
                if let Some(r) = f.r {
                    read.insert(k.clone(), raw.recipes[r].clone());
                }
                if let Some(w) = f.w {
                    write.insert(k, raw.recipes[w].clone());
                }
            }
            map.entry(d.pid).or_insert_with(|| {
                Arc::new(Spec {
                    pid: d.pid,
                    name: d.name,
                    typ: d.typ,
                    link: d.link,
                    dpi_max: d.dpi_max.unwrap_or(0),
                    poll_rates: d.poll_rates,
                    wave_dirs: d.wave_dirs.unwrap_or_default(),
                    read,
                    write,
                    unsupported: d.unsupported,
                })
            });
        }
        map
    })
}

// ------------------------------------------------------------------ building reports

#[derive(Clone, Debug)]
pub enum Param {
    Int(i64),
    Rgb(RazerRgb),
    Dpi(Vec<u16>),
    Str(String),
}

pub type Params = HashMap<String, Param>;

struct StepArgs<'a> {
    step: &'a Step,
    p: &'a Params,
    rgb_seen: usize,
}

impl Args for StepArgs<'_> {
    fn int(&mut self, index: usize, name: &str) -> Option<i64> {
        let a = self.step.args.get(index);
        if let Some(a) = a {
            if let Some(c) = a.get("c").and_then(Value::as_i64) {
                return Some(c);
            }
            if let Some(v) = a.get("v").and_then(Value::as_str) {
                if let Some(Param::Int(x)) = self.p.get(v) {
                    return Some(*x);
                }
            }
        }
        if let Some(Param::Int(x)) = self.p.get(name) {
            return Some(*x);
        }
        if name == "variable_storage" {
            return Some(1);
        }
        if name == "led_id" && a.is_some() {
            return Some(0);
        }
        None
    }

    fn rgb(&mut self, index: usize) -> Option<RazerRgb> {
        let idx = self
            .step
            .args
            .get(index)
            .and_then(|a| a.get("rgb"))
            .and_then(Value::as_u64)
            .map(|v| v as usize)
            .unwrap_or(self.rgb_seen);
        self.rgb_seen = idx + 1;
        match self.p.get(&format!("rgb{idx}")) {
            Some(Param::Rgb(c)) => Some(*c),
            _ => Some(RazerRgb::GREEN),
        }
    }

    fn dpi_list(&mut self) -> Vec<u16> {
        match self.p.get("dpi") {
            Some(Param::Dpi(v)) => v.clone(),
            _ => Vec::new(),
        }
    }
}

/// Builds one recipe step. Breathing and starlight come in single / dual / random flavours;
/// the recipe names one of them and `variant` picks another.
pub fn build_step(step: &Step, p: &Params) -> Option<RazerReport> {
    let mut func = step.func.clone();
    if let Some(Param::Str(v)) = p.get("variant") {
        if func.contains("_breathing_") || func.contains("_starlight_") {
            for suffix in ["_single", "_dual", "_random"] {
                if let Some(base) = func.strip_suffix(suffix) {
                    func = format!("{base}_{v}");
                    break;
                }
            }
        }
    }
    let mut args = StepArgs { step, p, rgb_seen: 0 };
    let mut r = chroma_ffi::build(&func, &mut args)?;
    r.transaction_id = step.tid;
    Some(r)
}

// ------------------------------------------------------------------ devices

pub trait Device: Send {
    fn key(&self) -> String;
    fn spec(&self) -> &Arc<Spec>;
    fn connection(&self) -> String;
    fn broken(&self) -> bool;
    fn status_text(&self) -> &'static str;
    /// Runs a feature's recipe. Returns the 80 argument bytes of the last reply.
    fn exec(&mut self, attr: &str, write: bool, p: &Params) -> Option<[u8; 80]>;
    fn probe(&mut self) -> bool {
        self.exec("firmware_version", false, &Params::new()).is_some()
    }
}

fn steps_for(spec: &Spec, attr: &str, write: bool) -> Option<Vec<Step>> {
    let table = if write { &spec.write } else { &spec.read };
    if let Some(s) = table.get(attr) {
        return Some(s.clone());
    }
    if attr == "firmware_version" {
        // Every device answers this; fall back to the standard request with the device's usual id.
        let tid = spec.read.values().find_map(|s| s.first().map(|x| x.tid)).unwrap_or(0xFF);
        return Some(vec![Step { func: "razer_chroma_standard_get_firmware_version".into(), tid, args: vec![] }]);
    }
    None
}

/// A real device, over hidapi feature reports.
pub struct HidDev {
    dev: hidapi::HidDevice,
    spec: Arc<Spec>,
    path: String,
    bluetooth: bool,
    last_status: u8,
    io_failures: u32,
    broken: bool,
}

impl HidDev {
    pub fn new(dev: hidapi::HidDevice, spec: Arc<Spec>, path: String, bluetooth: bool) -> Self {
        HidDev { dev, spec, path, bluetooth, last_status: 0, io_failures: 0, broken: false }
    }

    fn send(&mut self, report: &RazerReport) -> Option<[u8; 80]> {
        let buf = report.to_feature();
        for _attempt in 0..2 {
            if self.dev.send_feature_report(&buf).is_err() {
                self.io_failures += 1;
                if self.io_failures >= 3 {
                    self.broken = true;
                }
                self.last_status = 0xFF;
                sleep(Duration::from_millis(30));
                continue;
            }
            self.io_failures = 0;
            for poll in 0..14 {
                sleep(Duration::from_millis(if poll == 0 { 20 } else { 15 }));
                let mut resp = [0u8; 91];
                if self.dev.get_feature_report(&mut resp).is_err() {
                    self.last_status = 0xFF;
                    break;
                }
                let st = resp[1];
                self.last_status = st;
                match st {
                    0x00 | 0x01 => continue, // busy
                    0x02 if resp[7] == report.command_class && resp[8] == report.command_id => {
                        let mut a = [0u8; 80];
                        a.copy_from_slice(&resp[9..89]);
                        return Some(a);
                    }
                    0x02 => continue, // stale reply
                    _ => return None, // failure / timeout / not supported
                }
            }
        }
        None
    }
}

impl Device for HidDev {
    fn key(&self) -> String {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.path.hash(&mut h);
        format!("{:04X}@{:08X}", self.spec.pid, h.finish() as u32)
    }
    fn spec(&self) -> &Arc<Spec> {
        &self.spec
    }
    fn connection(&self) -> String {
        self.spec.describe_connection(self.bluetooth)
    }
    fn broken(&self) -> bool {
        self.broken
    }
    fn status_text(&self) -> &'static str {
        match self.last_status {
            0x02 => "OK",
            0x03 => "the device reported an error",
            0x04 => "no response (device off or asleep?)",
            0x05 => "not supported by this device",
            0xFF => "communication failed",
            _ => "no response",
        }
    }
    fn exec(&mut self, attr: &str, write: bool, p: &Params) -> Option<[u8; 80]> {
        let steps = steps_for(&self.spec, attr, write)?;
        let mut last = None;
        for st in &steps {
            let report = build_step(st, p)?;
            last = Some(self.send(&report)?);
        }
        last
    }
}

/// Fake device for --demo: real spec, replies in the same byte layout as hardware.
pub struct DemoDev {
    spec: Arc<Spec>,
    dpi: u32,
    poll: u32,
    idle: u32,
    active: u8,
    battery: u8,
    stages: Vec<u16>,
    bright: HashMap<String, u8>,
}

impl DemoDev {
    pub fn create() -> Vec<Box<dyn Device>> {
        [0x00B7u16, 0x028D, 0x0C04]
            .iter()
            .filter_map(|pid| db().get(pid).cloned())
            .map(|spec| {
                Box::new(DemoDev { spec, dpi: 1600, poll: 1000, idle: 300, active: 3, battery: 78, stages: vec![400, 800, 1600, 3200], bright: HashMap::new() })
                    as Box<dyn Device>
            })
            .collect()
    }
}

impl Device for DemoDev {
    fn key(&self) -> String {
        format!("DEMO{:04X}", self.spec.pid)
    }
    fn spec(&self) -> &Arc<Spec> {
        &self.spec
    }
    fn connection(&self) -> String {
        self.spec.describe_connection(false)
    }
    fn broken(&self) -> bool {
        false
    }
    fn status_text(&self) -> &'static str {
        "OK"
    }
    fn exec(&mut self, attr: &str, write: bool, p: &Params) -> Option<[u8; 80]> {
        if attr != "firmware_version" {
            for st in steps_for(&self.spec, attr, write)? {
                build_step(&st, p)?; // the real builders must accept these parameters
            }
        }
        let int = |k: &str| match p.get(k) {
            Some(Param::Int(v)) => *v,
            _ => 0,
        };
        let mut a = [0u8; 80];
        match attr {
            "firmware_version" => {
                a[0] = 1;
                a[1] = 4;
            }
            "charge_level" => a[1] = (self.battery as u32 * 255 / 100) as u8,
            "charge_status" => a[1] = 1,
            "dpi" => {
                if write {
                    self.dpi = int("dpi_x") as u32;
                }
                a[1] = (self.dpi >> 8) as u8;
                a[2] = self.dpi as u8;
                a[3] = a[1];
                a[4] = a[2];
            }
            "dpi_stages" => {
                if write {
                    if let Some(Param::Dpi(d)) = p.get("dpi") {
                        self.stages = d.chunks(2).map(|c| c[0]).collect();
                    }
                    self.active = int("active_stage") as u8;
                }
                a[1] = self.active;
                a[2] = self.stages.len() as u8;
                for (i, s) in self.stages.iter().enumerate() {
                    a[3 + i * 7] = i as u8;
                    a[4 + i * 7] = (s >> 8) as u8;
                    a[5 + i * 7] = *s as u8;
                }
            }
            "poll_rate" => {
                if write {
                    let hz = int("polling_rate") as u32;
                    self.poll = if self.spec.typ == "mouse" && hz > 1000 { 1000 } else { hz };
                }
                a[0] = if self.poll >= 1000 { 1 } else if self.poll >= 500 { 2 } else { 8 };
                a[1] = match self.poll { 8000 => 1, 4000 => 2, 2000 => 4, 1000 => 8, 500 => 0x10, 250 => 0x20, _ => 0x40 };
            }
            "device_idle_time" => {
                if write {
                    self.idle = int("idle_time") as u32;
                }
                a[0] = (self.idle >> 8) as u8;
                a[1] = self.idle as u8;
            }
            _ if attr.ends_with("brightness") => {
                if write {
                    self.bright.insert(attr.into(), int("brightness") as u8);
                }
                let b = *self.bright.get(attr).unwrap_or(&200);
                a[1] = b;
                a[2] = b;
            }
            _ => {}
        }
        Some(a)
    }
}

// ------------------------------------------------------------------ lighting zones

#[derive(Clone)]
pub struct Zone {
    pub id: String,
    pub label: String,
    pub effects: Vec<String>,
    pub brightness_attr: Option<String>,
}

const ZONE_PREFIXES: [&str; 9] = ["", "backlight_", "logo_", "scroll_", "left_", "right_", "charging_", "fast_charging_", "fully_charged_"];
const EFFECT_ORDER: [&str; 9] = ["static", "spectrum", "wave", "wheel", "breath", "reactive", "starlight", "blinking", "none"];

fn zone_label(id: &str, typ: &str) -> String {
    match id {
        "" => match typ {
            "keyboard" => "Keyboard",
            "mousemat" => "Mouse mat",
            _ => "Lighting",
        },
        "backlight" => "Backlight",
        "logo" => "Logo",
        "scroll" => "Scroll wheel",
        "left" => "Left strip",
        "right" => "Right strip",
        "charging" => "While charging",
        "fast_charging" => "Fast charging",
        "fully_charged" => "Fully charged",
        other => other,
    }
    .to_string()
}

pub fn zones(spec: &Spec) -> Vec<Zone> {
    let mut out = Vec::new();
    for p in ZONE_PREFIXES {
        let id = p.trim_end_matches('_').to_string();
        let effects: Vec<String> = EFFECT_ORDER.iter().filter(|e| spec.can_write(&format!("{p}matrix_effect_{e}"))).map(|e| e.to_string()).collect();
        let brightness_attr = [format!("{p}led_brightness"), format!("{p}matrix_brightness")].into_iter().find(|b| spec.can_write(b));
        if !effects.is_empty() || brightness_attr.is_some() {
            out.push(Zone { label: zone_label(&id, &spec.typ), id, effects, brightness_attr });
        }
    }
    out
}

// ------------------------------------------------------------------ operations
// Reply layouts follow the matching razer_attr_read_* functions in the OpenRazer drivers.

fn params(kv: &[(&str, Param)]) -> Params {
    kv.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
}

pub fn firmware(d: &mut dyn Device) -> Option<String> {
    d.exec("firmware_version", false, &Params::new()).map(|a| format!("v{}.{:02}", a[0], a[1]))
}

pub fn battery(d: &mut dyn Device) -> i32 {
    if !d.spec().can_read("charge_level") {
        return -1;
    }
    d.exec("charge_level", false, &Params::new()).map_or(-1, |a| (a[1] as f64 * 100.0 / 255.0).round() as i32)
}

pub fn charging(d: &mut dyn Device) -> i32 {
    if !d.spec().can_read("charge_status") {
        return -1;
    }
    d.exec("charge_status", false, &Params::new()).map_or(-1, |a| (a[1] == 1) as i32)
}

pub fn get_dpi(d: &mut dyn Device) -> u32 {
    if !d.spec().can_read("dpi") {
        return 0;
    }
    let byte = d.spec().read_fn("dpi").ends_with("_byte");
    d.exec("dpi", false, &Params::new()).map_or(0, |a| if byte { a[0] as u32 } else { ((a[1] as u32) << 8) | a[2] as u32 })
}

pub fn set_dpi(d: &mut dyn Device, dpi: u32) -> bool {
    d.exec("dpi", true, &params(&[("dpi_x", Param::Int(dpi as i64)), ("dpi_y", Param::Int(dpi as i64))])).is_some()
}

pub fn get_stages(d: &mut dyn Device) -> Option<(Vec<u32>, u32)> {
    if !d.spec().can_read("dpi_stages") {
        return None;
    }
    let a = d.exec("dpi_stages", false, &Params::new())?;
    let count = (a[2] as usize).min(5);
    let list: Vec<u32> = (0..count).map(|i| ((a[4 + i * 7] as u32) << 8) | a[5 + i * 7] as u32).collect();
    let mut active = a[1] as u32;
    if active < 1 || active as usize > list.len().max(1) {
        active = 1;
    }
    Some((list, active))
}

pub fn set_stages(d: &mut dyn Device, stages: &[u32], active: u32) -> bool {
    let dpi: Vec<u16> = stages.iter().flat_map(|s| [*s as u16, *s as u16]).collect();
    d.exec(
        "dpi_stages",
        true,
        &params(&[("count", Param::Int(stages.len() as i64)), ("active_stage", Param::Int(active as i64)), ("dpi", Param::Dpi(dpi))]),
    )
    .is_some()
}

pub fn get_polling(d: &mut dyn Device) -> u32 {
    if !d.spec().can_read("poll_rate") {
        return 0;
    }
    let v2 = d.spec().polling_v2();
    let Some(a) = d.exec("poll_rate", false, &Params::new()) else { return 0 };
    if v2 {
        match a[1] {
            0x01 => 8000,
            0x02 => 4000,
            0x04 => 2000,
            0x08 => 1000,
            0x10 => 500,
            0x20 => 250,
            0x40 => 125,
            _ => 0,
        }
    } else {
        match a[0] {
            0x01 => 1000,
            0x02 => 500,
            0x08 => 125,
            _ => 0,
        }
    }
}

pub fn set_polling(d: &mut dyn Device, hz: u32) -> bool {
    d.exec("poll_rate", true, &params(&[("polling_rate", Param::Int(hz as i64))])).is_some()
}

pub fn get_idle(d: &mut dyn Device) -> i32 {
    if !d.spec().can_read("device_idle_time") {
        return -1;
    }
    d.exec("device_idle_time", false, &Params::new()).map_or(-1, |a| ((a[0] as i32) << 8) | a[1] as i32)
}

pub fn set_idle(d: &mut dyn Device, seconds: u32) -> bool {
    d.exec("device_idle_time", true, &params(&[("idle_time", Param::Int(seconds.clamp(60, 900) as i64))])).is_some()
}

pub fn get_brightness(d: &mut dyn Device, z: &Zone) -> i32 {
    let Some(attr) = &z.brightness_attr else { return -1 };
    if !d.spec().can_read(attr) {
        return -1;
    }
    let f = d.spec().read_fn(attr).to_string();
    d.exec(attr, false, &Params::new()).map_or(-1, |a| {
        let raw = if f.contains("blade") || f.contains("dock") { a[1] } else { a[2] };
        (raw as f64 * 100.0 / 255.0).round() as i32
    })
}

pub fn set_brightness(d: &mut dyn Device, z: &Zone, percent: u32) -> bool {
    let Some(attr) = &z.brightness_attr else { return false };
    let raw = (percent.min(100) as f64 * 255.0 / 100.0).round() as i64;
    d.exec(attr, true, &params(&[("brightness", Param::Int(raw))])).is_some()
}

#[allow(clippy::too_many_arguments)]
pub fn set_effect(d: &mut dyn Device, z: &Zone, effect: &str, c1: RazerRgb, c2: RazerRgb, variant: Option<&str>, speed: u32, direction: u32) -> bool {
    let attr = if z.id.is_empty() { format!("matrix_effect_{effect}") } else { format!("{}_matrix_effect_{effect}", z.id) };
    let mut p = params(&[
        ("rgb0", Param::Rgb(c1)),
        ("rgb1", Param::Rgb(c2)),
        ("speed", Param::Int(speed as i64)),
        ("direction", Param::Int(direction as i64)),
        ("state", Param::Int(1)),
    ]);
    if let Some(v) = variant {
        p.insert("variant".into(), Param::Str(v.into()));
    }
    d.exec(&attr, true, &p).is_some()
}

// ------------------------------------------------------------------ self-test

#[cfg(test)]
mod tests {
    use super::*;

    fn used(attr: &str) -> bool {
        matches!(attr, "dpi" | "dpi_stages" | "poll_rate" | "charge_level" | "charge_status" | "device_idle_time" | "firmware_version")
            || attr.ends_with("brightness")
            || (attr.contains("matrix_effect_") && !attr.ends_with("_custom"))
    }

    /// Builds every protocol step RazerLite uses, for every known device, through the compiled OpenRazer C code.
    #[test]
    fn every_recipe_builds() {
        let p = params(&[
            ("dpi_x", Param::Int(1600)),
            ("dpi_y", Param::Int(1600)),
            ("count", Param::Int(2)),
            ("active_stage", Param::Int(1)),
            ("dpi", Param::Dpi(vec![800, 800, 1600, 1600])),
            ("polling_rate", Param::Int(1000)),
            ("idle_time", Param::Int(300)),
            ("brightness", Param::Int(128)),
            ("speed", Param::Int(2)),
            ("direction", Param::Int(1)),
            ("state", Param::Int(1)),
            ("rgb0", Param::Rgb(RazerRgb { r: 1, g: 2, b: 3 })),
            ("rgb1", Param::Rgb(RazerRgb { r: 4, g: 5, b: 6 })),
        ]);
        let (mut ok, mut fail) = (0, Vec::new());
        for spec in db().values() {
            for table in [&spec.read, &spec.write] {
                for (attr, steps) in table {
                    if !used(attr) || !has_builders(steps) || (attr == "dpi" && !spec.dpi_supported()) {
                        continue;
                    }
                    let variants: &[Option<&str>] = if attr.ends_with("breath") || attr.ends_with("starlight") { &[Some("single"), Some("dual"), Some("random")] } else { &[None] };
                    for v in variants {
                        let mut q = p.clone();
                        if let Some(v) = v {
                            q.insert("variant".into(), Param::Str(v.to_string()));
                        }
                        for st in steps {
                            match build_step(st, &q) {
                                Some(_) => ok += 1,
                                None => fail.push(format!("{:04X} {attr} {} {v:?}", spec.pid, st.func)),
                            }
                        }
                    }
                }
            }
        }
        println!("{} devices, {ok} steps built, {} failed", db().len(), fail.len());
        assert!(fail.is_empty(), "failed: {fail:?}");
        assert!(ok > 3000);
    }

    /// The C builders produce the same bytes as the protocol documentation (spot checks).
    #[test]
    fn known_reports() {
        let st = Step { func: "razer_chroma_misc_set_dpi_xy".into(), tid: 0x1F, args: vec![] };
        let r = build_step(&st, &params(&[("variable_storage", Param::Int(1)), ("dpi_x", Param::Int(1600)), ("dpi_y", Param::Int(800))])).unwrap();
        assert_eq!((r.command_class, r.command_id, r.data_size, r.transaction_id), (0x04, 0x05, 0x07, 0x1F));
        assert_eq!(&r.arguments[0..5], &[0x01, 0x06, 0x40, 0x03, 0x20]);
        let f = r.to_feature();
        let crc = f[3..=88].iter().fold(0u8, |c, b| c ^ b);
        assert_eq!(f[89], crc);

        let st = Step { func: "razer_chroma_extended_matrix_effect_static".into(), tid: 0x1F, args: vec![] };
        let r = build_step(&st, &params(&[("variable_storage", Param::Int(1)), ("led_id", Param::Int(5)), ("rgb0", Param::Rgb(RazerRgb { r: 0x44, g: 0xD6, b: 0x2C }))])).unwrap();
        assert_eq!((r.command_class, r.command_id), (0x0F, 0x02));
        assert_eq!(&r.arguments[0..9], &[0x01, 0x05, 0x01, 0x00, 0x00, 0x01, 0x44, 0xD6, 0x2C]);
    }
}
