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
}

#[derive(Deserialize)]
struct ViaDb {
    devices: Vec<ViaDef>,
}

pub fn db() -> &'static HashMap<(u16, u16), Arc<ViaDef>> {
    static DB: OnceLock<HashMap<(u16, u16), Arc<ViaDef>>> = OnceLock::new();
    DB.get_or_init(|| {
        let raw: ViaDb = serde_json::from_str(include_str!("via_devices.json")).expect("via_devices.json");
        raw.devices.into_iter().map(|d| ((d.vid, d.pid), Arc::new(d))).collect()
    })
}

pub struct ViaDev {
    hid: Box<dyn Hid>,
    pub def: Arc<ViaDef>,
    key: String,
    pub protocol: u16,
    pub firmware: Option<String>,
    values: HashMap<String, Vec<u8>>,
    failures: u32,
}

impl ViaDev {
    pub fn new(hid: Box<dyn Hid>, def: Arc<ViaDef>, key: String) -> ViaDev {
        ViaDev { hid, def, key, protocol: 0, firmware: None, values: HashMap::new(), failures: 0 }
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
        true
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
        json!({ "protocol": self.protocol, "controls": controls })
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
}

impl DemoVia {
    pub fn new() -> DemoVia {
        let mut values = HashMap::new();
        values.insert((3, 1), vec![200]);
        values.insert((3, 2), vec![4]);
        values.insert((3, 3), vec![128]);
        values.insert((3, 4), vec![85, 255]);
        DemoVia { values, reply: None }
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
