//! Fractal Design Scape headset (wired, or through its 2.4 GHz dongle).
//!
//! Protocol as used by Fractal's Adjust Pro web app (WebHID): output report 2 on vendor usage
//! page 0xFF00, payload [device type, command, args...]; the reply is an input report starting
//! with the same device type and command, then a status byte, then data. Commands to the
//! headset use device type 241 even when sent through the dongle, which relays them.

use crate::hidio::{request, Hid};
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
        ScapeDev { hid, key, via_dongle, firmware: None, state: ScapeState::default(), failures: 0 }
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
        true
    }

    pub fn json(&self) -> Value {
        let s = &self.state;
        json!({
            "connected": s.connected, "eqSlot": s.eq_slot, "lightOn": s.light_on, "micMuted": s.mic_muted,
            "boomMic": s.boom_mic, "sidetone": if s.sidetone_on || s.sidetone_code > 0 { level_from_code(s.sidetone_code) } else { 0 },
            "noiseCancelling": s.enc_on, "viaDongle": self.via_dongle,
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
            _ => return (false, "Unknown setting.".into()),
        };
        if !ok {
            return (false, "The headset didn't answer.".into());
        }
        let msg = match setting {
            "eq" => format!("EQ preset {}.", n.clamp(1, 3)),
            "noiseCancelling" => format!("Mic noise cancelling {}.", if on { "on" } else { "off" }),
            "light" => format!("Lighting {}.", if on { "on" } else { "off" }),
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

/// A Scape that answers like the real one (layout from Adjust Pro), for --demo and tests.
pub struct DemoScape {
    st: [u8; 41],
    reply: Option<Vec<u8>>,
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
        DemoScape { st, reply: None }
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
        assert!(s.set("eq", &json!(3)).0);
        s.refresh();
        assert_eq!(s.state.eq_slot, 3);
    }
}
