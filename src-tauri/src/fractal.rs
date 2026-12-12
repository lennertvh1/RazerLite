//! Fractal Design Scape headset (wired, or through its 2.4 GHz dongle).
//!
//! Protocol as used by Fractal's Adjust Pro web app (WebHID): output report 2 on vendor usage
//! page 0xFF00, payload [device type, command, args...]; the reply is an input report starting
//! with the same device type and command, then a status byte, then data. Commands to the
//! headset use device type 241 even when sent through the dongle, which relays them.

use crate::hidio::{request, Hid};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;

pub const FRACTAL_VID: u16 = 0x36BC;
pub const HEADSET_PID: u16 = 0x2001;
pub const DONGLE_PID: u16 = 0x0001;
pub const USAGE_PAGE: u16 = 0xFF00;
pub const USAGE: u16 = 0x01;

const REPORT_ID: u8 = 2;
const REPORT_LEN: usize = 64;

const HEADSET: u8 = 241; // DEVICE_TYPE_FACTORY_HEADSET
const DONGLE: u8 = 17; // DEVICE_TYPE_FACTORY_DONGLE
const EQ: u8 = 167; // DEVICE_TYPE_EQ
const EFFECT: u8 = 164; // DEVICE_TYPE_EFFECT

const GET_FW_VERSION: u8 = 1;
const GET_DEVICE_STATE: u8 = 33;
const SIDE_TONE_CONTROL: u8 = 52;
const ENC_CONTROL: u8 = 54;
const SELECT_EQ_MODE: u8 = 7;
const SELECT_EFFECT_SLOT: u8 = 4;

// Parametric EQ (device type 167), as Adjust Pro does it: settings, then biquad coefficients
// for each sample rate, then a commit that either previews (live) or stores the preset.
const SET_EQ_SETTINGS: u8 = 1;
const SET_EQ_COEF: u8 = 2;
const COMMIT_EQ: u8 = 3;
const GET_EQ_SETTINGS: u8 = 4;
const COMMIT_LIVE: u8 = 1;
const COMMIT_SAVE: u8 = 2;
pub const MAX_BANDS: usize = 5;
const ALL_RATES: u8 = 1 | 2 | 4;
const SAMPLE_RATES: [(u8, f64); 3] = [(1, 44000.0), (2, 48000.0), (4, 96000.0)];

/// Filter types, numbered as the headset expects them.
pub const PEAK: u8 = 0;
pub const LOW_SHELF: u8 = 1;
pub const HIGH_SHELF: u8 = 2;
pub const LOW_PASS: u8 = 3;
pub const HIGH_PASS: u8 = 4;
pub const NOTCH: u8 = 5;
pub const BAND_PASS: u8 = 6;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Band {
    #[serde(rename = "type")]
    pub kind: u8,
    pub freq: f64,
    pub gain: f64,
    pub q: f64,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct EqPreset {
    pub name: String,
    pub bands: Vec<Band>,
}

/// RBJ cookbook biquad, normalised (a0 = 1): returns ([b0, b1, b2], [a1, a2]). Same formulas as Adjust Pro.
pub fn biquad(b: &Band, fs: f64) -> ([f64; 3], [f64; 2]) {
    let w0 = 2.0 * std::f64::consts::PI * b.freq / fs;
    let (sn, cs) = (w0.sin(), w0.cos());
    let alpha = sn / (2.0 * b.q.max(0.01));
    let a = 10f64.powf(b.gain / 40.0);
    let sa = a.sqrt();
    let (bb, aa): ([f64; 3], [f64; 3]) = match b.kind {
        BAND_PASS => {
            let (h, d) = (sn / 2.0, 1.0 + alpha);
            ([h / d, 0.0, -h / d], [1.0, -2.0 * cs / d, (1.0 - alpha) / d])
        }
        HIGH_PASS => {
            let (l, d) = ((1.0 + cs) / 2.0, 1.0 + alpha);
            ([l / d, -(1.0 + cs) / d, l / d], [1.0, -2.0 * cs / d, (1.0 - alpha) / d])
        }
        LOW_PASS => {
            let (l, d) = ((1.0 - cs) / 2.0, 1.0 + alpha);
            ([l / d, (1.0 - cs) / d, l / d], [1.0, -2.0 * cs / d, (1.0 - alpha) / d])
        }
        NOTCH => {
            let d = 1.0 + alpha;
            ([1.0 / d, -2.0 * cs / d, 1.0 / d], [1.0, -2.0 * cs / d, (1.0 - alpha) / d])
        }
        LOW_SHELF => {
            let d = a + 1.0 + (a - 1.0) * cs + 2.0 * sa * alpha;
            (
                [a * (a + 1.0 - (a - 1.0) * cs + 2.0 * sa * alpha) / d, 2.0 * a * (a - 1.0 - (a + 1.0) * cs) / d, a * (a + 1.0 - (a - 1.0) * cs - 2.0 * sa * alpha) / d],
                [1.0, -2.0 * (a - 1.0 + (a + 1.0) * cs) / d, (a + 1.0 + (a - 1.0) * cs - 2.0 * sa * alpha) / d],
            )
        }
        HIGH_SHELF => {
            let d = 1.0 + a - (a - 1.0) * cs + 2.0 * sa * alpha;
            (
                [a * (a + 1.0 + (a - 1.0) * cs + 2.0 * sa * alpha) / d, -2.0 * a * (a - 1.0 + (a + 1.0) * cs) / d, a * (a + 1.0 + (a - 1.0) * cs - 2.0 * sa * alpha) / d],
                [1.0, 2.0 * (a - 1.0 - (a + 1.0) * cs) / d, (1.0 + a - (a - 1.0) * cs - 2.0 * sa * alpha) / d],
            )
        }
        _ => {
            let d = 1.0 + alpha / a;
            ([(1.0 + alpha * a) / d, -2.0 * cs / d, (1.0 - alpha * a) / d], [1.0, -2.0 * cs / d, (1.0 - alpha / a) / d])
        }
    };
    (bb, [aa[1], aa[2]])
}

/// Keeps a band inside what the headset and Adjust accept.
pub fn clamp_band(b: &Band) -> Band {
    Band { kind: b.kind.min(BAND_PASS), freq: b.freq.clamp(20.0, 20000.0).round(), gain: b.gain.clamp(-12.0, 12.0), q: b.q.clamp(0.1, 10.0) }
}

fn f32le(v: f64) -> [u8; 4] {
    (v as f32).to_le_bytes()
}

// Sidetone commands: Disable, Enable, VolUp, VolDown; the headset accepts at most 50 steps at a time.
const ST_VOL_UP: u8 = 2;
const ST_VOL_DOWN: u8 = 3;
const ST_MAX_STEPS: u32 = 50;

#[derive(Default, Clone)]
pub struct ScapeState {
    pub connected: bool,
    pub battery: i32,
    pub eq_slot: u8,
    pub light_on: bool,
    pub mic_muted: bool,
    pub boom_mic: bool,
    pub sidetone_on: bool,
    /// Raw sidetone code: 0 = off, otherwise 50 + level/2 (level 10..100).
    pub sidetone_code: u8,
    pub enc_on: bool,
}

pub struct ScapeDev {
    hid: Box<dyn Hid>,
    key: String,
    pub via_dongle: bool,
    pub firmware: Option<String>,
    pub state: ScapeState,
    /// The three EQ presets (index 0 = preset 1), read once when the headset connects.
    pub eq: Vec<EqPreset>,
    failures: u32,
}

/// Sidetone level 0..100 (steps of 10) <-> the headset's code.
pub fn level_from_code(code: u8) -> u32 {
    if code < 50 { 0 } else { (((code as u32 - 50) * 2).min(100) + 5) / 10 * 10 }
}
pub fn code_from_level(level: u32) -> u8 {
    let l = (level.min(100) + 5) / 10 * 10;
    if l == 0 { 0 } else { (50 + l / 2) as u8 }
}

impl ScapeDev {
    pub fn new(hid: Box<dyn Hid>, key: String, via_dongle: bool) -> ScapeDev {
        ScapeDev { hid, key, via_dongle, firmware: None, state: ScapeState::default(), eq: Vec::new(), failures: 0 }
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn broken(&self) -> bool {
        self.failures >= 4
    }

    /// Sends a command; returns the reply payload (without report id), whose [3..] is data.
    fn cmd(&mut self, payload: &[u8]) -> Option<Vec<u8>> {
        let mut out = vec![0u8; REPORT_LEN];
        out[0] = REPORT_ID;
        out[1..1 + payload.len()].copy_from_slice(payload);
        let (t, c) = (payload[0], payload[1]);
        // hidapi puts the report id first for numbered reports; accept either layout.
        let strip = |r: &[u8]| -> Vec<u8> { if r.len() > 2 && r[1] == t && r[2] == c { r[1..].to_vec() } else { r.to_vec() } };
        let r = request(self.hid.as_mut(), &out, REPORT_LEN, Duration::from_millis(1000), |r| {
            let d = strip(r);
            d.len() > 3 && d[0] == t && d[1] == c
        })
        .map(|r| strip(&r));
        match &r {
            Some(_) => self.failures = 0,
            None => self.failures += 1,
        }
        r
    }

    pub fn refresh(&mut self) -> bool {
        if self.via_dongle {
            let Some(d) = self.cmd(&[DONGLE, GET_DEVICE_STATE]) else { return false };
            self.state.connected = d[3] == 1;
            if !self.state.connected {
                return true; // dongle answers, headset off or out of range
            }
        } else {
            self.state.connected = true;
        }
        let Some(d) = self.cmd(&[HEADSET, GET_DEVICE_STATE]) else {
            self.state.connected = false;
            return self.via_dongle;
        };
        let b = |i: usize| d.get(i).copied().unwrap_or(0);
        self.state.boom_mic = b(3) == 0;
        self.state.mic_muted = b(4) == 0;
        self.state.eq_slot = b(5);
        self.state.light_on = b(6) != 0;
        self.state.battery = b(14) as i32;
        self.state.sidetone_on = b(15) == 1;
        self.state.sidetone_code = b(16);
        self.state.enc_on = b(19) == 1;
        if self.firmware.is_none() {
            if let Some(f) = self.cmd(&[HEADSET, GET_FW_VERSION]) {
                let s: String = f[3..].iter().take(16).take_while(|c| **c != 0).map(|c| *c as char).filter(|c| c.is_ascii_graphic() || *c == ' ').collect();
                if !s.is_empty() {
                    self.firmware = Some(s);
                }
            }
        }
        if self.eq.is_empty() {
            self.read_eq();
        }
        true
    }

    /// Reads presets 1..3. Presets 2 and 3 that were never changed live in factory slots 4 and 5.
    pub fn read_eq(&mut self) {
        let mut out = Vec::new();
        for slot in 1..=3u8 {
            let Some(mut d) = self.cmd(&[EQ, GET_EQ_SETTINGS, slot, 0]) else { return };
            let mut name = None;
            if slot != 1 && d.get(3).copied().unwrap_or(0) == 0 {
                let Some(f) = self.cmd(&[EQ, GET_EQ_SETTINGS, slot + 2, 0]) else { return };
                d = f;
                name = Some(if slot == 2 { "Clarity" } else { "Depth" }.to_string());
            }
            let name = name.or_else(|| {
                let m = self.cmd(&[EQ, GET_EQ_SETTINGS, slot, 1])?;
                let n = *m.get(3)? as usize;
                let raw = m.get(4..4 + n)?;
                (n > 0).then(|| String::from_utf8_lossy(raw).trim_matches(char::from(0)).to_string())
            });
            out.push(EqPreset { name: name.unwrap_or_else(|| format!("Preset {slot}")), bands: parse_bands(&d) });
        }
        self.eq = out;
    }

    /// Sends a preset to the headset. `save` stores it; otherwise it's a live preview until the next commit.
    pub fn write_eq(&mut self, slot: u8, name: &str, bands: &[Band], save: bool) -> bool {
        let mut bands: Vec<Band> = bands.iter().take(MAX_BANDS).map(clamp_band).collect();
        if bands.is_empty() {
            bands.push(Band { kind: PEAK, freq: 1000.0, gain: 0.0, q: 0.7 }); // flat
        }
        let mut settings = vec![EQ, SET_EQ_SETTINGS, (slot << 4) | ALL_RATES];
        for i in 0..MAX_BANDS {
            match bands.get(i) {
                Some(b) => {
                    let f = b.freq as u16;
                    settings.extend_from_slice(&[1, b.kind, f as u8, (f >> 8) as u8]);
                    settings.extend_from_slice(&f32le(b.gain));
                    settings.extend_from_slice(&f32le(b.q));
                }
                None => {
                    settings.extend_from_slice(&[0, PEAK, 32, 0]);
                    settings.extend_from_slice(&f32le(0.0));
                    settings.extend_from_slice(&f32le(0.5));
                }
            }
        }
        if self.cmd(&settings).is_none() {
            return false;
        }
        for (i, b) in bands.iter().enumerate() {
            for (rate, fs) in SAMPLE_RATES {
                let (bb, aa) = biquad(b, fs);
                let mut p = vec![EQ, SET_EQ_COEF, slot, rate, i as u8];
                for v in [bb[0], bb[1], bb[2], aa[0], aa[1]] {
                    p.extend_from_slice(&f32le(v));
                }
                if self.cmd(&p).is_none() {
                    return false;
                }
            }
        }
        let name: String = name.chars().filter(|c| c.is_ascii() && !c.is_ascii_control()).take(24).collect();
        let mut commit = vec![EQ, COMMIT_EQ, slot, if save { COMMIT_SAVE } else { COMMIT_LIVE }];
        commit.extend_from_slice(&f32le(0.0));
        commit.push(name.len() as u8);
        commit.extend_from_slice(name.as_bytes());
        if self.cmd(&commit).is_none() {
            return false;
        }
        if save {
            if let Some(p) = self.eq.get_mut(slot as usize - 1) {
                *p = EqPreset { name, bands };
            }
        }
        true
    }

    pub fn json(&self) -> Value {
        let s = &self.state;
        json!({
            "connected": s.connected, "eqSlot": s.eq_slot, "lightOn": s.light_on, "micMuted": s.mic_muted,
            "boomMic": s.boom_mic, "sidetone": if s.sidetone_on || s.sidetone_code > 0 { level_from_code(s.sidetone_code) } else { 0 },
            "noiseCancelling": s.enc_on, "viaDongle": self.via_dongle, "eq": self.eq,
        })
    }

    pub fn set(&mut self, setting: &str, value: &Value) -> (bool, String) {
        if !self.state.connected {
            return (false, "The headset is off or out of range.".into());
        }
        let n = value.as_i64().unwrap_or(0);
        let on = value.as_bool().unwrap_or(n != 0);
        let ok = match setting {
            "eq" => {
                let slot = n.clamp(1, 3) as u8; // the headset numbers its presets 1..3
                let ok = self.cmd(&[EQ, SELECT_EQ_MODE, slot]).is_some();
                if ok {
                    self.state.eq_slot = slot;
                }
                ok
            }
            "noiseCancelling" => {
                let ok = self.cmd(&[HEADSET, ENC_CONTROL, on as u8]).is_some();
                if ok {
                    self.state.enc_on = on;
                }
                ok
            }
            "light" => {
                let ok = self.cmd(&[EFFECT, SELECT_EFFECT_SLOT, on as u8]).is_some();
                if ok {
                    self.state.light_on = on;
                }
                ok
            }
            "sidetone" => self.set_sidetone(n.clamp(0, 100) as u32),
            "eqBands" => {
                let slot = value.get("slot").and_then(Value::as_i64).unwrap_or(0);
                if !(1..=3).contains(&slot) {
                    return (false, "Pick preset 1, 2 or 3.".into());
                }
                let bands: Vec<Band> = value.get("bands").cloned().and_then(|b| serde_json::from_value(b).ok()).unwrap_or_default();
                let save = value.get("save").and_then(Value::as_bool).unwrap_or(false);
                let name = value.get("name").and_then(Value::as_str).unwrap_or("Custom").to_string();
                let ok = self.write_eq(slot as u8, &name, &bands, save);
                if ok && !save {
                    return (true, String::new());
                }
                ok
            }
            _ => return (false, "Unknown setting.".into()),
        };
        if !ok {
            return (false, "The headset didn't answer.".into());
        }
        let msg = match setting {
            "eq" => format!("EQ preset {}.", n.clamp(1, 3)),
            "noiseCancelling" => format!("Mic noise cancelling {}.", if on { "on" } else { "off" }),
            "light" => format!("Lighting {}.", if on { "on" } else { "off" }),
            "eqBands" => format!("Saved to preset {} on the headset.", value.get("slot").and_then(Value::as_i64).unwrap_or(1)),
            _ => format!("Sidetone {}%.", level_from_code(self.state.sidetone_code)),
        };
        (true, msg)
    }

    /// Sidetone is set in relative steps, like Adjust Pro does: up or down from the current code.
    fn set_sidetone(&mut self, level: u32) -> bool {
        let target = code_from_level(level) as i32;
        let mut current = self.state.sidetone_code as i32;
        if current > 0 && current < 50 {
            current = 0;
        }
        let mut delta = target - current;
        // From off, the first step up lands on the lowest audible level (code 50).
        while delta != 0 {
            let steps = (delta.unsigned_abs()).min(ST_MAX_STEPS);
            let mode = if delta > 0 { ST_VOL_UP } else { ST_VOL_DOWN };
            let Some(r) = self.cmd(&[HEADSET, SIDE_TONE_CONTROL, mode, steps as u8]) else { return false };
            self.state.sidetone_on = r[3] == 1;
            self.state.sidetone_code = r[4];
            let now = r[4] as i32;
            let before = delta;
            delta = target - now;
            if delta.signum() != before.signum() || delta.abs() >= before.abs() {
                break; // the headset clamped; take what it reports
            }
        }
        true
    }
}

/// Bands from a GET_EQ_SETTINGS reply: 12 bytes each from offset 3 (enabled, type, freq u16, gain f32, Q f32).
fn parse_bands(d: &[u8]) -> Vec<Band> {
    let f32at = |i: usize| d.get(i..i + 4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64).unwrap_or(0.0);
    let mut out = Vec::new();
    for l in 0..MAX_BANDS {
        let base = 3 + 12 * l;
        if d.get(base).copied().unwrap_or(0) == 0 || d.len() < base + 12 {
            continue;
        }
        let freq = d[base + 2] as f64 + ((d[base + 3] as u16) << 8) as f64;
        if freq > 20000.0 {
            continue;
        }
        let round = |v: f64, k: f64| (v * k).round() / k;
        out.push(Band { kind: d[base + 1], freq, gain: round(f32at(base + 4), 10.0), q: round(f32at(base + 8), 100.0) });
    }
    out
}

/// A Scape that answers like the real one (layout from Adjust Pro), for --demo and tests.
pub struct DemoScape {
    st: [u8; 41],
    reply: Option<Vec<u8>>,
    /// EQ slots 1..5 (4 and 5 are the factory copies of 2 and 3): settings bytes from offset 2, and names.
    eq: [Vec<u8>; 6],
    names: [String; 6],
    pending: Vec<u8>,
}

fn demo_eq(slot: u8, bands: &[(u8, u16, f32, f32)]) -> Vec<u8> {
    let mut v = vec![(slot << 4) | ALL_RATES];
    for i in 0..MAX_BANDS {
        let (en, (k, f, g, q)) = match bands.get(i) {
            Some(b) => (1, *b),
            None => (0, (PEAK, 32, 0.0, 0.5)),
        };
        v.extend_from_slice(&[en, k, f as u8, (f >> 8) as u8]);
        v.extend_from_slice(&g.to_le_bytes());
        v.extend_from_slice(&q.to_le_bytes());
    }
    v
}

impl DemoScape {
    pub fn new() -> DemoScape {
        let mut st = [0u8; 41];
        st[3] = 0; // boom mic attached
        st[4] = 1; // not muted
        st[5] = 1; // EQ slot 1
        st[6] = 1; // light on
        st[14] = 82; // battery %
        st[15] = 1;
        st[16] = 60; // sidetone 20 %
        st[19] = 1; // ENC on
        let empty = vec![0u8; 61];
        DemoScape {
            st,
            reply: None,
            eq: [
                Vec::new(),
                demo_eq(1, &[(LOW_SHELF, 120, 3.0, 0.7), (PEAK, 3000, -2.0, 1.2), (HIGH_SHELF, 9000, 2.0, 0.7)]),
                empty.clone(),
                empty,
                demo_eq(4, &[(PEAK, 2500, 4.0, 1.0), (LOW_SHELF, 150, -3.0, 0.7)]),
                demo_eq(5, &[(LOW_SHELF, 90, 6.0, 0.7), (PEAK, 1200, -1.5, 0.9)]),
            ],
            names: ["".into(), "Balance".into(), "".into(), "".into(), "".into(), "".into()],
            pending: Vec::new(),
        }
    }
}

impl Hid for DemoScape {
    fn write(&mut self, data: &[u8]) -> bool {
        let p = &data[1..];
        let mut r = vec![REPORT_ID, p[0], p[1], 0];
        match (p[0], p[1]) {
            (DONGLE, GET_DEVICE_STATE) => r.push(1),
            (HEADSET, GET_DEVICE_STATE) => {
                // payload: [type, cmd, status, state bytes from offset 3...]
                let mut payload = self.st.to_vec();
                payload[0] = p[0];
                payload[1] = p[1];
                payload[2] = 0;
                r = [vec![REPORT_ID], payload].concat();
            }
            (HEADSET, GET_FW_VERSION) => r.extend_from_slice(b"1.2.7\0"),
            (EQ, GET_EQ_SETTINGS) => {
                let slot = (p[2] as usize).min(5);
                if p[3] == 0 {
                    r = vec![REPORT_ID, p[0], p[1]];
                    r.extend_from_slice(&self.eq[slot]);
                } else {
                    r = vec![REPORT_ID, p[0], p[1], 0, self.names[slot].len() as u8];
                    r.extend_from_slice(self.names[slot].as_bytes());
                }
            }
            (EQ, SET_EQ_SETTINGS) => self.pending = p[2..63].to_vec(),
            (EQ, SET_EQ_COEF) => {}
            (EQ, COMMIT_EQ) => {
                if p[3] == COMMIT_SAVE {
                    let slot = (p[2] as usize).min(3);
                    self.eq[slot] = self.pending.clone();
                    let n = p[8] as usize;
                    self.names[slot] = String::from_utf8_lossy(&p[9..9 + n]).into_owned();
                }
            }
            (EQ, SELECT_EQ_MODE) => self.st[5] = p[2],
            (HEADSET, ENC_CONTROL) => self.st[19] = p[2],
            (EFFECT, SELECT_EFFECT_SLOT) => self.st[6] = p[2],
            (HEADSET, SIDE_TONE_CONTROL) => {
                let mut c = self.st[16] as i32;
                let s = p[3] as i32;
                match p[2] {
                    ST_VOL_UP => c = if c == 0 { 50 + (s - 1).max(0) } else { c + s },
                    ST_VOL_DOWN => c = if c - s < 50 { 0 } else { c - s },
                    _ => {}
                }
                self.st[16] = c.clamp(0, 100) as u8;
                self.st[15] = (self.st[16] > 0) as u8;
                // payload: [type, cmd, status, state, code]
                r = vec![REPORT_ID, p[0], p[1], 0, self.st[15], self.st[16]];
            }
            _ => {}
        }
        r.resize(REPORT_LEN, 0);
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
    fn biquads_match_the_cookbook() {
        // 0 dB peak is a pass-through; a high shelf at +6 dB lifts the top end by ~6 dB.
        let (b, a) = biquad(&Band { kind: PEAK, freq: 1000.0, gain: 0.0, q: 0.7 }, 48000.0);
        assert!((b[0] - 1.0).abs() < 1e-9 && (b[1] - a[0]).abs() < 1e-9 && (b[2] - a[1]).abs() < 1e-9);
        let (b, a) = biquad(&Band { kind: HIGH_SHELF, freq: 1000.0, gain: 6.0, q: 0.7 }, 48000.0);
        let nyquist = (b[0] - b[1] + b[2]) / (1.0 - a[0] + a[1]); // response at fs/2 (z = -1)
        assert!((20.0 * nyquist.abs().log10() - 6.0).abs() < 0.05, "{nyquist}");
        let (b, a) = biquad(&Band { kind: LOW_SHELF, freq: 1000.0, gain: -6.0, q: 0.7 }, 48000.0);
        let dc = (b[0] + b[1] + b[2]) / (1.0 + a[0] + a[1]); // response at 0 Hz (z = 1)
        assert!((20.0 * dc.abs().log10() + 6.0).abs() < 0.05, "{dc}");
    }

    #[test]
    fn sidetone_codes_match_adjust_pro() {
        // Adjust Pro's table: raw value b*16 + (b & 15) -> slider; i.e. code 55 -> 10 %, 100 -> 100 %.
        for (code, level) in [(0u8, 0u32), (55, 10), (60, 20), (75, 50), (95, 90), (100, 100)] {
            assert_eq!(level_from_code(code), level, "code {code}");
            assert_eq!(code_from_level(level), code, "level {level}");
        }
    }

    #[test]
    fn talks_to_a_simulated_scape() {
        let mut s = ScapeDev::new(Box::new(DemoScape::new()), "t".into(), true);
        assert!(s.refresh());
        assert!(s.state.connected);
        assert_eq!(s.state.battery, 82);
        assert_eq!(level_from_code(s.state.sidetone_code), 20);
        assert_eq!(s.firmware.as_deref(), Some("1.2.7"));
        assert!(s.set("eq", &json!(2)).0);
        assert!(s.set("sidetone", &json!(70)).0);
        assert_eq!(level_from_code(s.state.sidetone_code), 70);
        assert!(s.set("sidetone", &json!(0)).0);
        assert_eq!(s.state.sidetone_code, 0);
        s.refresh();
        assert_eq!(s.state.eq_slot, 2);
        assert_eq!(s.eq.len(), 3);
        assert_eq!(s.eq[0].name, "Balance");
        assert_eq!(s.eq[1].name, "Clarity"); // never changed: read from the factory slot
        assert_eq!(s.eq[0].bands.len(), 3);
        assert_eq!(s.eq[0].bands[0], Band { kind: LOW_SHELF, freq: 120.0, gain: 3.0, q: 0.7 });
        let mine = vec![Band { kind: PEAK, freq: 1000.0, gain: 5.5, q: 1.4 }, Band { kind: HIGH_PASS, freq: 40.0, gain: 0.0, q: 0.7 }];
        assert!(s.set("eqBands", &json!({"slot": 2, "name": "Mine", "bands": mine, "save": true})).0);
        s.eq.clear();
        s.refresh();
        assert_eq!(s.eq[1].name, "Mine");
        assert_eq!(s.eq[1].bands, mine);
        assert!(s.set("eq", &json!(3)).0);
        s.refresh();
        assert_eq!(s.state.eq_slot, 3);
    }
}
