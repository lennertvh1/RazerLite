//! QMK/VIA keyboards (Keychron): the VIA raw HID protocol, 32-byte reports on usage page 0xFF60.
//! Which controls a keyboard has comes from its VIA definition (tools/gen_via.py).

use crate::hidio::{request, Hid};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

pub const KEYCHRON_VID: u16 = 0x3434;
pub const RAW_USAGE_PAGE: u16 = 0xFF60;
pub const RAW_USAGE: u16 = 0x61;
const REPORT: usize = 32;

// QMK quantum/via.h
const ID_GET_PROTOCOL_VERSION: u8 = 0x01;
const ID_GET_KEYBOARD_VALUE: u8 = 0x02;
const ID_CUSTOM_SET_VALUE: u8 = 0x07;
const ID_CUSTOM_GET_VALUE: u8 = 0x08;
const ID_CUSTOM_SAVE: u8 = 0x09;
const ID_UNHANDLED: u8 = 0xFF;
const ID_FIRMWARE_VERSION: u8 = 0x04;
const ID_SET_KEYCODE: u8 = 0x05;
const ID_MACRO_COUNT: u8 = 0x0C;
const ID_MACRO_BUFFER_SIZE: u8 = 0x0D;
const ID_MACRO_GET_BUFFER: u8 = 0x0E;
const ID_MACRO_SET_BUFFER: u8 = 0x0F;
const ID_LAYER_COUNT: u8 = 0x11;
const ID_KEYMAP_GET_BUFFER: u8 = 0x12;
const ID_GET_ENCODER: u8 = 0x14;
const ID_SET_ENCODER: u8 = 0x15;
const CHUNK: usize = 28;

// Keychron's own commands (keyboards/keychron/common/keychron_raw_hid.h), only in newer firmware.
const KC_GET_PROTOCOL_VERSION: u8 = 0xA0;
const KC_MISC: u8 = 0xA7;
const MISC_GET_PROTOCOL: u8 = 0x01;
const DEBOUNCE_GET: u8 = 0x05;
const DEBOUNCE_SET: u8 = 0x06;
const LPM_GET: u8 = 0x0B;
const LPM_SET: u8 = 0x0C;
const RATE_GET: u8 = 0x0D;
const RATE_SET: u8 = 0x0E;
const NKRO_GET: u8 = 0x12;
const NKRO_SET: u8 = 0x13;
const MISC_DEBOUNCE: u8 = 1 << 2;
const MISC_LPM: u8 = 1 << 4;
const MISC_RATE: u8 = 1 << 5;
const MISC_NKRO: u8 = 1 << 7;

#[derive(Deserialize, Clone, Debug)]
pub struct Control {
    pub name: String,
    pub label: Option<String>,
    #[serde(default)]
    pub group: String,
    #[serde(rename = "type")]
    pub typ: String,
    pub channel: u8,
    pub id: u8,
    #[serde(default)]
    pub options: Value,
    #[serde(rename = "showIf", default)]
    pub show_if: Option<String>,
}

impl Control {
    /// Bytes this value takes on the wire (VIA: colour = hue + saturation, ranges above 255 = 16-bit).
    fn width(&self) -> usize {
        match self.typ.as_str() {
            "color" => 2,
            "keycode" => 2,
            "range" if self.options.get(1).and_then(Value::as_u64).unwrap_or(255) > 255 => 2,
            _ => 1,
        }
    }
}

#[derive(Deserialize)]
pub struct ViaDef {
    pub vid: u16,
    pub pid: u16,
    pub name: String,
    #[serde(default)]
    pub controls: Vec<Control>,
    #[serde(default)]
    pub rows: Option<u8>,
    #[serde(default)]
    pub cols: Option<u8>,
    #[serde(default)]
    pub layout: Option<usize>,
    #[serde(default)]
    pub custom: Option<usize>,
}

#[derive(Deserialize)]
struct ViaDb {
    devices: Vec<ViaDef>,
    #[serde(default)]
    layouts: Vec<Value>,
    #[serde(rename = "customKeycodes", default)]
    custom_keycodes: Vec<Value>,
}

struct Db {
    devices: HashMap<(u16, u16), Arc<ViaDef>>,
    layouts: Vec<Value>,
    customs: Vec<Value>,
}

fn full_db() -> &'static Db {
    static DB: OnceLock<Db> = OnceLock::new();
    DB.get_or_init(|| {
        let raw: ViaDb = serde_json::from_str(include_str!("via_devices.json")).expect("via_devices.json");
        Db {
            devices: raw.devices.into_iter().map(|d| ((d.vid, d.pid), Arc::new(d))).collect(),
            layouts: raw.layouts,
            customs: raw.custom_keycodes,
        }
    })
}

pub fn db() -> &'static HashMap<(u16, u16), Arc<ViaDef>> {
    &full_db().devices
}

/// Keychron's extra settings, when the firmware has them.
#[derive(Default, Clone)]
pub struct KcSettings {
    pub debounce: Option<(u8, u8)>,
    pub nkro: Option<bool>,
    pub rate: Option<(u8, u8)>,
    pub lpm: Option<(u16, u16)>,
}

pub struct ViaDev {
    hid: Box<dyn Hid>,
    pub def: Arc<ViaDef>,
    key: String,
    pub protocol: u16,
    pub firmware: Option<String>,
    values: HashMap<String, Vec<u8>>,
    failures: u32,
    loaded: bool,
    pub layers: u8,
    /// layers × rows × cols keycodes.
    pub keymap: Vec<u16>,
    /// Per layer, per encoder: [counter-clockwise, clockwise].
    pub encoders: Vec<Vec<[u16; 2]>>,
    pub macro_size: usize,
    pub macros: Vec<Vec<u8>>,
    pub kc: KcSettings,
}

impl ViaDev {
    pub fn new(hid: Box<dyn Hid>, def: Arc<ViaDef>, key: String) -> ViaDev {
        ViaDev {
            hid,
            def,
            key,
            protocol: 0,
            firmware: None,
            values: HashMap::new(),
            failures: 0,
            loaded: false,
            layers: 0,
            keymap: Vec::new(),
            encoders: Vec::new(),
            macro_size: 0,
            macros: Vec::new(),
            kc: KcSettings::default(),
        }
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn broken(&self) -> bool {
        self.failures >= 3
    }

    fn cmd(&mut self, data: &[u8]) -> Option<Vec<u8>> {
        // Report id 0 (QMK's raw HID is unnumbered), then exactly 32 bytes.
        let mut out = vec![0u8; REPORT + 1];
        out[1..1 + data.len().min(REPORT)].copy_from_slice(&data[..data.len().min(REPORT)]);
        let first = data[0];
        let r = request(self.hid.as_mut(), &out, REPORT, Duration::from_millis(600), |r| !r.is_empty() && (r[0] == first || r[0] == ID_UNHANDLED));
        match &r {
            Some(_) => self.failures = 0,
            None => self.failures += 1,
        }
        r.filter(|r| r[0] != ID_UNHANDLED)
    }

    /// Reads the protocol version and every control's current value.
    pub fn refresh(&mut self) -> bool {
        let Some(v) = self.cmd(&[ID_GET_PROTOCOL_VERSION]) else { return false };
        self.protocol = ((v[1] as u16) << 8) | v[2] as u16;
        if self.firmware.is_none() {
            if let Some(f) = self.cmd(&[ID_GET_KEYBOARD_VALUE, ID_FIRMWARE_VERSION]) {
                let n = u32::from_be_bytes([f[2], f[3], f[4], f[5]]);
                if n != 0 {
                    self.firmware = Some(format!("{n:#010x}"));
                }
            }
        }
        for c in self.def.controls.clone() {
            if let Some(r) = self.cmd(&[ID_CUSTOM_GET_VALUE, c.channel, c.id]) {
                self.values.insert(c.name.clone(), r[3..3 + c.width()].to_vec());
            }
        }
        if !self.loaded {
            self.load_all();
        }
        true
    }

    fn dims(&self) -> (usize, usize) {
        (self.def.rows.unwrap_or(0) as usize, self.def.cols.unwrap_or(0) as usize)
    }

    fn encoder_count(&self) -> usize {
        self.def
            .layout
            .and_then(|i| full_db().layouts.get(i))
            .and_then(Value::as_array)
            .map(|keys| keys.iter().filter_map(|k| k.get(6).and_then(Value::as_i64)).filter(|e| *e >= 0).map(|e| e as usize + 1).max().unwrap_or(0))
            .unwrap_or(0)
    }

    /// Reads the keymap of every layer, the knobs, the macros and Keychron's own settings.
    pub fn load_all(&mut self) {
        self.loaded = true;
        let (rows, cols) = self.dims();
        self.layers = self.cmd(&[ID_LAYER_COUNT]).map(|r| r[1]).unwrap_or(0);
        if rows > 0 && cols > 0 && self.layers > 0 {
            let total = self.layers as usize * rows * cols * 2;
            let mut buf = Vec::with_capacity(total);
            let mut off = 0usize;
            while off < total {
                let n = CHUNK.min(total - off);
                let Some(r) = self.cmd(&[ID_KEYMAP_GET_BUFFER, (off >> 8) as u8, off as u8, n as u8]) else { break };
                buf.extend_from_slice(&r[4..4 + n]);
                off += n;
            }
            if buf.len() == total {
                self.keymap = buf.chunks(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
            }
        }
        let enc = self.encoder_count();
        self.encoders = (0..self.layers)
            .map(|l| {
                (0..enc)
                    .map(|e| {
                        let get = |s: &mut Self, dir: u8| s.cmd(&[ID_GET_ENCODER, l, e as u8, dir]).map(|r| u16::from_be_bytes([r[4], r[5]])).unwrap_or(0);
                        [get(self, 0), get(self, 1)]
                    })
                    .collect()
            })
            .collect();
        self.read_macros();
        self.read_keychron();
    }

    fn read_macros(&mut self) {
        let count = self.cmd(&[ID_MACRO_COUNT]).map(|r| r[1] as usize).unwrap_or(0);
        let size = self.cmd(&[ID_MACRO_BUFFER_SIZE]).map(|r| ((r[1] as usize) << 8) | r[2] as usize).unwrap_or(0);
        self.macro_size = size;
        self.macros.clear();
        if count == 0 || size == 0 {
            return;
        }
        let mut buf = Vec::with_capacity(size);
        let mut off = 0usize;
        // Stop once every macro's terminator has been seen; the rest of the buffer is unused.
        while off < size && buf.iter().filter(|b| **b == 0).count() < count {
            let n = CHUNK.min(size - off);
            let Some(r) = self.cmd(&[ID_MACRO_GET_BUFFER, (off >> 8) as u8, off as u8, n as u8]) else { return };
            buf.extend_from_slice(&r[4..4 + n]);
            off += n;
        }
        let mut parts: Vec<Vec<u8>> = buf.split(|b| *b == 0).map(|p| p.to_vec()).take(count).collect();
        parts.resize(count, Vec::new());
        self.macros = parts;
    }

    fn read_keychron(&mut self) {
        self.kc = KcSettings::default();
        if self.cmd(&[KC_GET_PROTOCOL_VERSION]).is_none() {
            return;
        }
        let Some(m) = self.cmd(&[KC_MISC, MISC_GET_PROTOCOL]) else { return };
        let feats = m[5];
        if feats & MISC_DEBOUNCE != 0 {
            self.kc.debounce = self.cmd(&[KC_MISC, DEBOUNCE_GET]).filter(|r| r[2] == 0).map(|r| (r[4], r[5]));
        }
        if feats & MISC_NKRO != 0 {
            self.kc.nkro = self.cmd(&[KC_MISC, NKRO_GET]).filter(|r| r[2] == 0 && r[3] & 0b110 != 0).map(|r| r[3] & 1 == 1);
        }
        if feats & MISC_RATE != 0 {
            self.kc.rate = self.cmd(&[KC_MISC, RATE_GET]).filter(|r| r[2] == 0).map(|r| (r[3], r[4]));
        }
        if feats & MISC_LPM != 0 {
            self.kc.lpm = self.cmd(&[KC_MISC, LPM_GET]).filter(|r| r[2] == 0).map(|r| (u16::from_le_bytes([r[3], r[4]]), u16::from_le_bytes([r[5], r[6]])));
        }
    }

    pub fn set_key(&mut self, layer: u8, row: u8, col: u8, code: u16) -> (bool, String) {
        let (rows, cols) = self.dims();
        if layer >= self.layers || row as usize >= rows || col as usize >= cols {
            return (false, "That key isn't on this keyboard.".into());
        }
        if self.cmd(&[ID_SET_KEYCODE, layer, row, col, (code >> 8) as u8, code as u8]).is_none() {
            return (false, format!("{} didn't accept the change.", self.def.name));
        }
        let i = (layer as usize * rows + row as usize) * cols + col as usize;
        if let Some(k) = self.keymap.get_mut(i) {
            *k = code;
        }
        (true, String::new())
    }

    pub fn set_encoder(&mut self, layer: u8, id: u8, dir: u8, code: u16) -> (bool, String) {
        if self.cmd(&[ID_SET_ENCODER, layer, id, dir.min(1), (code >> 8) as u8, code as u8]).is_none() {
            return (false, format!("{} didn't accept the change.", self.def.name));
        }
        if let Some(e) = self.encoders.get_mut(layer as usize).and_then(|l| l.get_mut(id as usize)) {
            e[dir.min(1) as usize] = code;
        }
        (true, String::new())
    }

    /// Writes all macros (each a byte string in VIA's macro format, without the terminating 0).
    pub fn set_macros(&mut self, macros: Vec<Vec<u8>>) -> (bool, String) {
        let count = self.macros.len();
        let mut macros = macros;
        macros.resize(count, Vec::new());
        let mut buf: Vec<u8> = Vec::new();
        for m in &macros {
            buf.extend(m.iter().copied().filter(|b| *b != 0));
            buf.push(0);
        }
        if buf.len() > self.macro_size {
            return (false, format!("The macros are too long: {} of {} bytes.", buf.len(), self.macro_size));
        }
        for (i, chunk) in buf.chunks(CHUNK).enumerate() {
            let off = i * CHUNK;
            let mut p = vec![ID_MACRO_SET_BUFFER, (off >> 8) as u8, off as u8, chunk.len() as u8];
            p.extend_from_slice(chunk);
            if self.cmd(&p).is_none() {
                return (false, format!("{} didn't accept the macros.", self.def.name));
            }
        }
        self.macros = macros.into_iter().map(|m| m.into_iter().filter(|b| *b != 0).collect()).collect();
        (true, "Macros saved to the keyboard.".into())
    }

    pub fn set_keychron(&mut self, setting: &str, v: &Value) -> (bool, String) {
        let n = |k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
        let (msg, ok) = match setting {
            "debounce" => {
                let (t, ms) = (n("type").min(6) as u8, n("time").min(255) as u8);
                let ok = self.cmd(&[KC_MISC, DEBOUNCE_SET, t, ms]).is_some_and(|r| r[2] == 0);
                if ok {
                    self.kc.debounce = Some((t, ms));
                }
                (format!("Debounce set to {ms} ms."), ok)
            }
            "nkro" => {
                let on = v.get("on").and_then(Value::as_bool).unwrap_or(false);
                let ok = self.cmd(&[KC_MISC, NKRO_SET, on as u8]).is_some_and(|r| r[2] == 0);
                if ok {
                    self.kc.nkro = Some(on);
                }
                (format!("N-key rollover {}.", if on { "on" } else { "off" }), ok)
            }
            "rate" => {
                let div = n("div").min(6) as u8;
                let ok = self.cmd(&[KC_MISC, RATE_SET, div]).is_some_and(|r| r[2] == 0);
                if ok {
                    if let Some(r) = self.kc.rate.as_mut() {
                        r.0 = div;
                    }
                }
                (format!("Report rate {} Hz.", 8000 >> div), ok)
            }
            "lpm" => {
                let (b, i) = (n("backlight").clamp(5, 65535) as u16, n("idle").clamp(60, 65535) as u16);
                let [b0, b1] = b.to_le_bytes();
                let [i0, i1] = i.to_le_bytes();
                let ok = self.cmd(&[KC_MISC, LPM_SET, b0, b1, i0, i1]).is_some_and(|r| r[2] == 0);
                if ok {
                    self.kc.lpm = Some((b, i));
                }
                ("Sleep timers saved.".to_string(), ok)
            }
            _ => return (false, "Unknown setting.".into()),
        };
        if ok { (true, msg) } else { (false, format!("{} didn't accept the change.", self.def.name)) }
    }

    pub fn keyboard_json(&self) -> Value {
        let db = full_db();
        let (rows, cols) = self.dims();
        let kc = &self.kc;
        json!({
            "rows": rows, "cols": cols, "layers": self.layers, "keymap": self.keymap, "encoders": self.encoders,
            "keys": self.def.layout.and_then(|i| db.layouts.get(i)).cloned().unwrap_or(Value::Array(vec![])),
            "custom": self.def.custom.and_then(|i| db.customs.get(i)).cloned().unwrap_or(Value::Array(vec![])),
            "macros": self.macros, "macroSize": self.macro_size,
            "keychron": {
                "debounce": kc.debounce.map(|(t, ms)| json!({"type": t, "time": ms})),
                "nkro": kc.nkro,
                "rate": kc.rate.map(|(d, mask)| json!({"div": d, "mask": mask})),
                "lpm": kc.lpm.map(|(b, i)| json!({"backlight": b, "idle": i})),
            },
        })
    }

    fn number(&self, c: &Control) -> i64 {
        let v = self.values.get(&c.name);
        match (c.width(), v) {
            (2, Some(b)) if b.len() >= 2 && c.typ != "color" => ((b[0] as i64) << 8) | b[1] as i64,
            (_, Some(b)) if !b.is_empty() => b[0] as i64,
            _ => 0,
        }
    }

    pub fn json(&self) -> Value {
        let controls: Vec<Value> = self
            .def
            .controls
            .iter()
            .map(|c| {
                let value = if c.typ == "color" {
                    let b = self.values.get(&c.name).cloned().unwrap_or(vec![0, 0]);
                    json!([b.first().copied().unwrap_or(0), b.get(1).copied().unwrap_or(0)])
                } else {
                    json!(self.number(c))
                };
                json!({ "name": c.name, "label": c.label, "group": c.group, "type": c.typ, "options": c.options, "showIf": c.show_if, "value": value })
            })
            .collect();
        json!({ "protocol": self.protocol, "controls": controls, "keyboard": self.keyboard_json() })
    }

    /// Sets one control. `value` is a number, or [hue, saturation] for colours.
    pub fn set(&mut self, name: &str, value: &Value, save: bool) -> (bool, String) {
        let Some(c) = self.def.controls.iter().find(|c| c.name == name).cloned() else {
            return (false, "Unknown setting.".into());
        };
        let bytes: Vec<u8> = if c.typ == "color" {
            let hs: Vec<u8> = value.as_array().map(|a| a.iter().map(|x| x.as_u64().unwrap_or(0).min(255) as u8).collect()).unwrap_or_default();
            if hs.len() != 2 {
                return (false, "Colour needs hue and saturation.".into());
            }
            hs
        } else {
            let n = value.as_i64().unwrap_or(0).max(0);
            if c.width() == 2 { vec![(n >> 8) as u8, n as u8] } else { vec![n.min(255) as u8] }
        };
        let mut msg = vec![ID_CUSTOM_SET_VALUE, c.channel, c.id];
        msg.extend_from_slice(&bytes);
        if self.cmd(&msg).is_none() {
            return (false, format!("{} didn't accept the change.", self.def.name));
        }
        self.values.insert(c.name.clone(), bytes);
        if save {
            // Writes to the keyboard's EEPROM, so the UI only asks for it when a slider is let go.
            self.cmd(&[ID_CUSTOM_SAVE, c.channel]);
        }
        (true, format!("{} updated.", c.label.as_deref().unwrap_or("Setting")))
    }
}

/// A Keychron-style keyboard that answers like real firmware, for --demo and tests.
pub struct DemoVia {
    values: HashMap<(u8, u8), Vec<u8>>,
    reply: Option<Vec<u8>>,
    /// Dynamic keymap EEPROM: 4 layers of rows × cols, big-endian keycodes.
    keymap: Vec<u8>,
    cols: usize,
    rows: usize,
    encoders: HashMap<(u8, u8, u8), u16>,
    macros: Vec<u8>,
    kc: (u8, u8, u8, u8, u16, u16), // debounce type, time, nkro, rate div, lpm backlight, lpm idle
}

pub const DEMO_LAYERS: usize = 4;

impl DemoVia {
    #[cfg(test)]
    pub fn new() -> DemoVia {
        DemoVia::with_matrix(6, 21)
    }

    pub fn with_matrix(rows: usize, cols: usize) -> DemoVia {
        let mut values = HashMap::new();
        values.insert((3, 1), vec![200]);
        values.insert((3, 2), vec![4]);
        values.insert((3, 3), vec![128]);
        values.insert((3, 4), vec![85, 255]);
        // Something that looks like a real keyboard: a typical row-by-row ANSI order on layer 0,
        // media keys on the F-row of layer 1, the rest transparent.
        let rows_kc: [&[u16]; 6] = [
            &[0x29, 0x3A, 0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x40, 0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x7E00, 0x7E01, 0x7E02, 0x7E03, 0x7E04],
            &[0x35, 0x1E, 0x1F, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x2D, 0x2E, 0x2A, 0x49, 0x4A, 0x4B, 0x53, 0x54, 0x55, 0x56],
            &[0x2B, 0x14, 0x1A, 0x08, 0x15, 0x17, 0x1C, 0x18, 0x0C, 0x12, 0x13, 0x2F, 0x30, 0x31, 0x4C, 0x4D, 0x4E, 0x5F, 0x60, 0x61, 0x57],
            &[0x39, 0x04, 0x16, 0x07, 0x09, 0x0A, 0x0B, 0x0D, 0x0E, 0x0F, 0x33, 0x34, 0x00, 0x28, 0x00, 0x00, 0x00, 0x5C, 0x5D, 0x5E, 0x00],
            &[0xE1, 0x00, 0x1D, 0x1B, 0x06, 0x19, 0x05, 0x11, 0x10, 0x36, 0x37, 0x38, 0x00, 0xE5, 0x00, 0x52, 0x00, 0x59, 0x5A, 0x5B, 0x58],
            &[0xE0, 0xE3, 0xE2, 0x00, 0x00, 0x00, 0x2C, 0x00, 0x00, 0x00, 0xE6, 0x5221, 0xE4, 0x50, 0x51, 0x4F, 0x00, 0x62, 0x00, 0x63, 0x00],
        ];
        let mut keymap = Vec::with_capacity(DEMO_LAYERS * rows * cols * 2);
        for layer in 0..DEMO_LAYERS {
            for r in 0..rows {
                for c in 0..cols {
                    let base = rows_kc.get(r).and_then(|x| x.get(c)).copied().unwrap_or(0);
                    let code = match layer {
                        0 | 2 => base,
                        _ if r == 0 && (1..=12).contains(&c) => [0xC1, 0xC2, 0x7820, 0x7821, 0x7E05, 0x7E06, 0xAE, 0xAC, 0xAD, 0xA8, 0xAA, 0xA9][c - 1],
                        _ => 0x0001, // KC_TRANSPARENT
                    };
                    keymap.extend_from_slice(&code.to_be_bytes());
                }
            }
        }
        let mut macros = vec![0u8; 1024];
        let hello = b"Hello from RazerLite!";
        macros[..hello.len()].copy_from_slice(hello);
        // macro 1: Ctrl+Shift+Esc (task manager) as down/tap/up actions
        let m1 = [0x01, 0x02, 0xE0, 0x01, 0x02, 0xE1, 0x01, 0x01, 0x29, 0x01, 0x03, 0xE1, 0x01, 0x03, 0xE0];
        macros[hello.len() + 1..hello.len() + 1 + m1.len()].copy_from_slice(&m1);
        DemoVia { values, reply: None, keymap, cols, rows, encoders: HashMap::new(), macros, kc: (0, 5, 1, 3, 300, 1800) }
    }
}

impl Hid for DemoVia {
    fn write(&mut self, data: &[u8]) -> bool {
        let d = &data[1..]; // skip report id
        let mut r = vec![0u8; REPORT];
        r[..d.len().min(REPORT)].copy_from_slice(&d[..d.len().min(REPORT)]);
        match d[0] {
            ID_GET_PROTOCOL_VERSION => {
                r[1] = 0;
                r[2] = 12;
            }
            ID_GET_KEYBOARD_VALUE => r[2..6].copy_from_slice(&[0x00, 0x01, 0x02, 0x03]),
            ID_CUSTOM_GET_VALUE => {
                let v = self.values.get(&(d[1], d[2])).cloned().unwrap_or(vec![0, 0]);
                r[3..3 + v.len()].copy_from_slice(&v);
            }
            ID_CUSTOM_SET_VALUE => {
                let w = if d[2] == 4 { 2 } else { 1 };
                self.values.insert((d[1], d[2]), d[3..3 + w].to_vec());
            }
            ID_CUSTOM_SAVE => {}
            ID_LAYER_COUNT => r[1] = DEMO_LAYERS as u8,
            ID_KEYMAP_GET_BUFFER | ID_MACRO_GET_BUFFER => {
                let src = if d[0] == ID_KEYMAP_GET_BUFFER { &self.keymap } else { &self.macros };
                let (off, n) = (((d[1] as usize) << 8) | d[2] as usize, d[3] as usize);
                for i in 0..n {
                    r[4 + i] = src.get(off + i).copied().unwrap_or(0);
                }
            }
            ID_SET_KEYCODE => {
                let i = ((d[1] as usize * self.rows + d[2] as usize) * self.cols + d[3] as usize) * 2;
                if i + 1 < self.keymap.len() {
                    self.keymap[i] = d[4];
                    self.keymap[i + 1] = d[5];
                }
            }
            ID_GET_ENCODER => {
                let v = self.encoders.get(&(d[1], d[2], d[3])).copied().unwrap_or(if d[3] == 0 { 0xAA } else { 0xA9 });
                r[4..6].copy_from_slice(&v.to_be_bytes());
            }
            ID_SET_ENCODER => {
                self.encoders.insert((d[1], d[2], d[3]), u16::from_be_bytes([d[4], d[5]]));
            }
            ID_MACRO_COUNT => r[1] = 16,
            ID_MACRO_BUFFER_SIZE => r[1..3].copy_from_slice(&(self.macros.len() as u16).to_be_bytes()),
            ID_MACRO_SET_BUFFER => {
                let (off, n) = (((d[1] as usize) << 8) | d[2] as usize, d[3] as usize);
                for i in 0..n {
                    if off + i < self.macros.len() {
                        self.macros[off + i] = d[4 + i];
                    }
                }
            }
            KC_GET_PROTOCOL_VERSION => {
                r[1] = 2;
                r[3] = 2;
            }
            KC_MISC => match d[1] {
                MISC_GET_PROTOCOL => {
                    r[2] = 0;
                    r[5] = MISC_DEBOUNCE | MISC_NKRO | MISC_RATE | MISC_LPM;
                }
                DEBOUNCE_GET => {
                    r[2] = 0;
                    r[4] = self.kc.0;
                    r[5] = self.kc.1;
                }
                DEBOUNCE_SET => {
                    self.kc.0 = d[2];
                    self.kc.1 = d[3];
                    r[2] = 0;
                }
                NKRO_GET => {
                    r[2] = 0;
                    r[3] = self.kc.2 | 0b10;
                }
                NKRO_SET => {
                    self.kc.2 = d[2];
                    r[2] = 0;
                }
                RATE_GET => {
                    r[2] = 0;
                    r[3] = self.kc.3;
                    r[4] = 0x7F;
                }
                RATE_SET => {
                    self.kc.3 = d[2];
                    r[2] = 0;
                }
                LPM_GET => {
                    r[2] = 0;
                    r[3..5].copy_from_slice(&self.kc.4.to_le_bytes());
                    r[5..7].copy_from_slice(&self.kc.5.to_le_bytes());
                }
                LPM_SET => {
                    self.kc.4 = u16::from_le_bytes([d[2], d[3]]);
                    self.kc.5 = u16::from_le_bytes([d[4], d[5]]);
                    r[2] = 0;
                }
                _ => r[0] = ID_UNHANDLED,
            },
            _ => r[0] = ID_UNHANDLED,
        }
        self.reply = Some(r);
        true
    }
    fn read(&mut self, buf: &mut [u8], _timeout_ms: i32) -> Option<usize> {
        match self.reply.take() {
            Some(r) => {
                buf[..r.len()].copy_from_slice(&r);
                Some(r.len())
            }
            None => Some(0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keymap_macros_and_keychron_settings() {
        let def = db().get(&(0x3434, 0x0250)).expect("K5 Pro").clone();
        let (rows, cols) = (def.rows.unwrap() as usize, def.cols.unwrap() as usize);
        let mut v = ViaDev::new(Box::new(DemoVia::with_matrix(rows, cols)), def, "t".into());
        assert!(v.refresh());
        assert_eq!(v.layers as usize, DEMO_LAYERS);
        assert_eq!(v.keymap.len(), DEMO_LAYERS * rows * cols);
        assert_eq!(v.keymap[cols + 1], 0x1E); // row 1, col 1: "1"
        assert!(v.set_key(2, 3, 1, 0x0029).0);
        assert_eq!(v.macros.len(), 16);
        assert_eq!(v.macros[0], b"Hello from RazerLite!");
        assert!(v.set_macros(vec![b"abc".to_vec(), vec![1, 1, 0x29]]).0);
        assert!(v.set_keychron("debounce", &json!({"type": 0, "time": 8})).0);
        assert!(v.set_keychron("nkro", &json!({"on": false})).0);
        v.loaded = false;
        v.refresh();
        assert_eq!(v.keymap[(2 * rows + 3) * cols + 1], 0x0029);
        assert_eq!(v.macros[0], b"abc");
        assert_eq!(v.macros[1], vec![1, 1, 0x29]);
        assert_eq!(v.kc.debounce, Some((0, 8)));
        assert_eq!(v.kc.nkro, Some(false));
        let j = v.json();
        assert_eq!(j["keyboard"]["keys"].as_array().unwrap().len(), 108);
        assert!(j["keyboard"]["custom"].as_array().unwrap().len() >= 10);
    }

    #[test]
    fn definitions_load() {
        let d = db();
        assert!(d.len() >= 100, "{}", d.len());
        let with_lighting = d.values().filter(|x| x.controls.iter().any(|c| c.name == "id_qmk_rgb_matrix_effect")).count();
        assert!(with_lighting >= 90);
    }

    #[test]
    fn read_and_set_through_the_protocol() {
        let def = db().values().find(|x| x.controls.len() == 4).unwrap().clone();
        let mut v = ViaDev::new(Box::new(DemoVia::new()), def, "t".into());
        assert!(v.refresh());
        assert_eq!(v.protocol, 12);
        let j = v.json();
        let effect = j["controls"].as_array().unwrap().iter().find(|c| c["name"] == "id_qmk_rgb_matrix_effect").unwrap();
        assert_eq!(effect["value"], 4);
        assert!(v.set("id_qmk_rgb_matrix_color", &json!([10, 200]), true).0);
        assert!(v.set("id_qmk_rgb_matrix_brightness", &json!(77), false).0);
        v.refresh();
        let j = v.json();
        let get = |n: &str| j["controls"].as_array().unwrap().iter().find(|c| c["name"] == n).unwrap()["value"].clone();
        assert_eq!(get("id_qmk_rgb_matrix_color"), json!([10, 200]));
        assert_eq!(get("id_qmk_rgb_matrix_brightness"), json!(77));
    }
}
