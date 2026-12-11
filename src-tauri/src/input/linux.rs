//! Linux: evdev + uinput, works on X11 and Wayland.
//!
//! While at least one button is remapped, RazerLite grabs the Razer mouse's input device
//! (exclusive access) and replays everything through a virtual mouse, except the remapped
//! buttons. With no remapping it doesn't grab anything, so a crash can't leave the mouse dead.

use super::{lookup, remap_active, set_hook_problem, ActionKind, Handler, KeyCombo, MouseBtn, MODS};
use evdev::uinput::{VirtualDevice, VirtualDeviceBuilder};
use evdev::{AttributeSet, Device, EventType, InputEvent, Key, RelativeAxisType};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

const BTN_LEFT: u16 = 0x110;
const BTN_RIGHT: u16 = 0x111;
const BTN_MIDDLE: u16 = 0x112;
const BTN_SIDE: u16 = 0x113;
const BTN_EXTRA: u16 = 0x114;

fn is_razer_mouse(d: &Device) -> bool {
    d.input_id().vendor() == crate::devices::RAZER_VID
        && d.supported_keys().map_or(false, |k| k.contains(Key::new(BTN_LEFT)) && (k.contains(Key::new(BTN_SIDE)) || k.contains(Key::new(BTN_MIDDLE))))
}

pub fn start_hook(handler: Handler) -> bool {
    // Check up front whether we may open input devices at all.
    let mut any_razer = false;
    let mut readable = false;
    if let Ok(dir) = std::fs::read_dir("/dev/input") {
        for e in dir.flatten() {
            let p = e.path();
            if !p.file_name().map_or(false, |n| n.to_string_lossy().starts_with("event")) {
                continue;
            }
            match Device::open(&p) {
                Ok(d) if is_razer_mouse(&d) => {
                    any_razer = true;
                    readable = true;
                }
                Ok(_) => {}
                Err(_) => {}
            }
        }
    }
    let uinput_ok = std::fs::OpenOptions::new().write(true).open("/dev/uinput").is_ok();
    if !uinput_ok {
        set_hook_problem(Some("No access to /dev/uinput. Install the .deb/.rpm package (it adds a udev rule) or use Fix permissions in Settings.".into()));
    } else if !any_razer {
        set_hook_problem(Some("No Razer mouse found among the input devices (or no permission to read them).".into()));
    }
    let _ = readable;

    let running: Arc<Mutex<HashSet<PathBuf>>> = Arc::new(Mutex::new(HashSet::new()));
    thread::Builder::new()
        .name("hook-scan".into())
        .spawn(move || loop {
            if let Ok(dir) = std::fs::read_dir("/dev/input") {
                for e in dir.flatten() {
                    let p = e.path();
                    if !p.file_name().map_or(false, |n| n.to_string_lossy().starts_with("event")) {
                        continue;
                    }
                    if running.lock().map_or(true, |r| r.contains(&p)) {
                        continue;
                    }
                    let Ok(d) = Device::open(&p) else { continue };
                    if !is_razer_mouse(&d) {
                        continue;
                    }
                    if let Ok(mut r) = running.lock() {
                        r.insert(p.clone());
                    }
                    set_hook_problem(None);
                    let h = handler.clone();
                    let running2 = running.clone();
                    thread::spawn(move || {
                        watch(d, h);
                        if let Ok(mut r) = running2.lock() {
                            r.remove(&p);
                        }
                    });
                }
            }
            thread::sleep(Duration::from_secs(3));
        })
        .ok();
    uinput_ok
}

fn btn(code: u16) -> Option<MouseBtn> {
    match code {
        BTN_MIDDLE => Some(MouseBtn::Middle),
        BTN_SIDE => Some(MouseBtn::Back),
        BTN_EXTRA => Some(MouseBtn::Forward),
        _ => None,
    }
}

fn mirror(d: &Device) -> Option<VirtualDevice> {
    let mut b = VirtualDeviceBuilder::new().ok()?.name("RazerLite virtual mouse");
    if let Some(keys) = d.supported_keys() {
        b = b.with_keys(keys).ok()?;
    }
    if let Some(rel) = d.supported_relative_axes() {
        b = b.with_relative_axes(rel).ok()?;
    }
    b.build().ok()
}

/// Reads one Razer mouse until it disappears.
fn watch(mut d: Device, handler: Handler) {
    let mut grabbed = false;
    let mut virt: Option<VirtualDevice> = None;
    let mut swallowed: HashSet<u16> = HashSet::new();
    loop {
        let want = remap_active();
        if want && !grabbed {
            if let Some(v) = mirror(&d) {
                if d.grab().is_ok() {
                    virt = Some(v);
                    grabbed = true;
                }
            }
        } else if !want && grabbed {
            let _ = d.ungrab();
            grabbed = false;
            virt = None;
        }
        let events: Vec<InputEvent> = match d.fetch_events() {
            Ok(evs) => evs.collect(),
            Err(_) => return, // unplugged
        };
        if !grabbed {
            continue; // not taken over: the system already received these
        }
        let mut out = Vec::with_capacity(events.len());
        for ev in events {
            if ev.event_type() == EventType::SYNCHRONIZATION {
                continue; // VirtualDevice::emit adds the SYN_REPORT
            }
            if ev.event_type() == EventType::KEY {
                if let Some(b) = btn(ev.code()) {
                    match ev.value() {
                        1 => {
                            if handler(b, true) {
                                swallowed.insert(ev.code());
                                continue;
                            }
                        }
                        0 => {
                            if swallowed.remove(&ev.code()) {
                                handler(b, false);
                                continue;
                            }
                        }
                        _ if swallowed.contains(&ev.code()) => continue, // autorepeat
                        _ => {}
                    }
                }
            }
            out.push(ev);
        }
        if let Some(v) = virt.as_mut() {
            if !out.is_empty() {
                let _ = v.emit(&out);
            }
        }
    }
}

/// A virtual keyboard + mouse for sending keys and clicks.
pub struct Output {
    dev: Option<VirtualDevice>,
}

impl Output {
    pub fn new() -> Output {
        let mut keys = AttributeSet::<Key>::new();
        for k in super::KEYS {
            if k.3 != u16::MAX {
                keys.insert(Key::new(k.3));
            }
        }
        for m in MODS {
            keys.insert(Key::new(m.2));
        }
        for code in [158u16, 159, 164, 163, 165, 115, 114, 113, BTN_LEFT, BTN_RIGHT, BTN_MIDDLE] {
            keys.insert(Key::new(code));
        }
        let mut rel = AttributeSet::<RelativeAxisType>::new();
        rel.insert(RelativeAxisType::REL_X);
        rel.insert(RelativeAxisType::REL_Y);
        let dev = VirtualDeviceBuilder::new()
            .ok()
            .and_then(|b| b.name("RazerLite keys").with_keys(&keys).ok())
            .and_then(|b| b.with_relative_axes(&rel).ok())
            .and_then(|b| b.build().ok());
        Output { dev }
    }

    fn emit(&mut self, codes: &[(u16, i32)]) {
        if let Some(d) = self.dev.as_mut() {
            let evs: Vec<InputEvent> = codes.iter().map(|(c, v)| InputEvent::new(EventType::KEY, *c, *v)).collect();
            let _ = d.emit(&evs);
        }
    }

    pub fn combo(&mut self, c: &KeyCombo, down: bool) {
        let Some((_, _, code)) = c.key.as_deref().and_then(lookup) else { return };
        if code == u16::MAX {
            return;
        }
        let mods: Vec<u16> = [c.ctrl, c.alt, c.shift, c.win].iter().zip(MODS.iter()).filter(|(on, _)| **on).map(|(_, m)| m.2).collect();
        let mut seq = Vec::new();
        if down {
            seq.extend(mods.iter().map(|m| (*m, 1)));
            seq.push((code, 1));
        } else {
            seq.push((code, 0));
            seq.extend(mods.iter().rev().map(|m| (*m, 0)));
        }
        self.emit(&seq);
    }

    pub fn action(&mut self, k: ActionKind, down: bool) {
        let v = down as i32;
        match k {
            ActionKind::LeftClick => self.emit(&[(BTN_LEFT, v)]),
            ActionKind::RightClick => self.emit(&[(BTN_RIGHT, v)]),
            ActionKind::MiddleClick => self.emit(&[(BTN_MIDDLE, v)]),
            _ if !down => {}
            ActionKind::DoubleClick => {
                self.emit(&[(BTN_LEFT, 1)]);
                self.emit(&[(BTN_LEFT, 0)]);
                self.emit(&[(BTN_LEFT, 1)]);
                self.emit(&[(BTN_LEFT, 0)]);
            }
            _ => {
                let code = match k {
                    ActionKind::BrowserBack => 158,
                    ActionKind::BrowserForward => 159,
                    ActionKind::PlayPause => 164,
                    ActionKind::NextTrack => 163,
                    ActionKind::PrevTrack => 165,
                    ActionKind::VolumeUp => 115,
                    ActionKind::VolumeDown => 114,
                    ActionKind::Mute => 113,
                    _ => return,
                };
                self.emit(&[(code, 1)]);
                self.emit(&[(code, 0)]);
            }
        }
    }
}
