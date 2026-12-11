//! macOS: a CGEventTap for the extra mouse buttons (needs Accessibility permission),
//! CGEvent for keys and clicks, and NSEvent "system defined" events for media keys.

use super::{lookup, set_hook_problem, ActionKind, Handler, KeyCombo, MouseBtn, MODS};
use core_foundation::base::TCFType;
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
use core_foundation::runloop::{kCFRunLoopCommonModes, CFRunLoop};
use core_foundation::string::{CFString, CFStringRef};
use core_graphics::event::{
    CGEvent, CGEventFlags, CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement, CGEventType, CGMouseButton, EventField,
};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use std::os::raw::c_void;
use std::sync::mpsc::channel;
use std::time::Duration;

/// Marks events RazerLite posts itself, so the tap lets them through.
const MAGIC: i64 = 0x524C_4954; // "RLIT"

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    static kAXTrustedCheckOptionPrompt: CFStringRef;
    fn AXIsProcessTrustedWithOptions(options: *const c_void) -> bool;
}

#[link(name = "AppKit", kind = "framework")]
extern "C" {}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGEventPost(tap: u32, event: *const c_void);
}

fn accessibility_trusted(prompt: bool) -> bool {
    unsafe {
        let key = CFString::wrap_under_get_rule(kAXTrustedCheckOptionPrompt);
        let dict = CFDictionary::from_CFType_pairs(&[(key.as_CFType(), CFBoolean::from(prompt).as_CFType())]);
        AXIsProcessTrustedWithOptions(dict.as_concrete_TypeRef() as *const c_void)
    }
}

pub fn start_hook(handler: Handler) -> bool {
    if !accessibility_trusted(true) {
        set_hook_problem(Some(
            "macOS needs your permission: allow RazerLite under System Settings › Privacy & Security › Accessibility, then restart RazerLite.".into(),
        ));
        return false;
    }
    let (tx, rx) = channel();
    std::thread::Builder::new()
        .name("hook".into())
        .spawn(move || {
            let h = handler.clone();
            let tap = CGEventTap::new(
                CGEventTapLocation::Session,
                CGEventTapPlacement::HeadInsertEventTap,
                CGEventTapOptions::Default,
                vec![CGEventType::OtherMouseDown, CGEventType::OtherMouseUp],
                move |_proxy, etype, event| {
                    if event.get_integer_value_field(EventField::EVENT_SOURCE_USER_DATA) == MAGIC {
                        return Some(event.clone());
                    }
                    let down = matches!(etype, CGEventType::OtherMouseDown);
                    let b = match event.get_integer_value_field(EventField::MOUSE_EVENT_BUTTON_NUMBER) {
                        2 => Some(MouseBtn::Middle),
                        3 => Some(MouseBtn::Back),
                        4 => Some(MouseBtn::Forward),
                        _ => None,
                    };
                    match b {
                        Some(b) if h(b, down) => None, // swallow
                        _ => Some(event.clone()),
                    }
                },
            );
            match tap {
                Ok(tap) => unsafe {
                    let Ok(source) = tap.mach_port.create_runloop_source(0) else {
                        let _ = tx.send(false);
                        return;
                    };
                    CFRunLoop::get_current().add_source(&source, kCFRunLoopCommonModes);
                    tap.enable();
                    let _ = tx.send(true);
                    CFRunLoop::run_current();
                },
                Err(_) => {
                    let _ = tx.send(false);
                }
            }
        })
        .ok();
    let ok = rx.recv_timeout(Duration::from_secs(3)).unwrap_or(false);
    if !ok {
        set_hook_problem(Some("macOS refused the event tap. Check Accessibility permission for RazerLite.".into()));
    }
    ok
}

pub struct Output {
    source: Option<CGEventSource>,
}

impl Output {
    pub fn new() -> Output {
        Output { source: CGEventSource::new(CGEventSourceStateID::HIDSystemState).ok() }
    }

    fn post(&self, e: CGEvent) {
        e.set_integer_value_field(EventField::EVENT_SOURCE_USER_DATA, MAGIC);
        e.post(CGEventTapLocation::HID);
    }

    fn key(&self, code: u16, down: bool, flags: CGEventFlags) {
        let Some(src) = self.source.clone() else { return };
        if let Ok(e) = CGEvent::new_keyboard_event(src, code, down) {
            e.set_flags(flags);
            self.post(e);
        }
    }

    pub fn combo(&mut self, c: &KeyCombo, down: bool) {
        let Some((_, code, _)) = c.key.as_deref().and_then(lookup) else { return };
        if code == u16::MAX {
            return;
        }
        let mut flags = CGEventFlags::CGEventFlagNull;
        if c.ctrl {
            flags |= CGEventFlags::CGEventFlagControl;
        }
        if c.alt {
            flags |= CGEventFlags::CGEventFlagAlternate;
        }
        if c.shift {
            flags |= CGEventFlags::CGEventFlagShift;
        }
        if c.win {
            flags |= CGEventFlags::CGEventFlagCommand;
        }
        let mods: Vec<u16> = [c.ctrl, c.alt, c.shift, c.win].iter().zip(MODS.iter()).filter(|(on, _)| **on).map(|(_, m)| m.1).collect();
        if down {
            for m in &mods {
                self.key(*m, true, flags);
            }
            self.key(code, true, flags);
        } else {
            self.key(code, false, flags);
            for m in mods.iter().rev() {
                self.key(*m, false, CGEventFlags::CGEventFlagNull);
            }
        }
    }

    fn click(&self, down_t: CGEventType, up_t: CGEventType, button: CGMouseButton, down: bool) {
        let Some(src) = self.source.clone() else { return };
        let Ok(here) = CGEvent::new(src.clone()) else { return };
        let loc = here.location();
        if let Ok(e) = CGEvent::new_mouse_event(src, if down { down_t } else { up_t }, loc, button) {
            self.post(e);
        }
    }

    pub fn action(&mut self, k: ActionKind, down: bool) {
        match k {
            ActionKind::LeftClick => self.click(CGEventType::LeftMouseDown, CGEventType::LeftMouseUp, CGMouseButton::Left, down),
            ActionKind::RightClick => self.click(CGEventType::RightMouseDown, CGEventType::RightMouseUp, CGMouseButton::Right, down),
            ActionKind::MiddleClick => self.click(CGEventType::OtherMouseDown, CGEventType::OtherMouseUp, CGMouseButton::Center, down),
            _ if !down => {}
            ActionKind::DoubleClick => {
                for d in [true, false, true, false] {
                    self.click(CGEventType::LeftMouseDown, CGEventType::LeftMouseUp, CGMouseButton::Left, d);
                }
            }
            // Back / forward: Command+[ and Command+], what Safari, Finder and most Mac apps use.
            ActionKind::BrowserBack | ActionKind::BrowserForward => {
                let code = if k == ActionKind::BrowserBack { 0x21 } else { 0x1E };
                self.key(code, true, CGEventFlags::CGEventFlagCommand);
                self.key(code, false, CGEventFlags::CGEventFlagCommand);
            }
            _ => {
                // NX_KEYTYPE_* values from IOKit's ev_keymap.h
                let nx = match k {
                    ActionKind::VolumeUp => 0,
                    ActionKind::VolumeDown => 1,
                    ActionKind::Mute => 7,
                    ActionKind::PlayPause => 16,
                    ActionKind::NextTrack => 17,
                    ActionKind::PrevTrack => 18,
                    _ => return,
                };
                media_key(nx, true);
                media_key(nx, false);
            }
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct NSPoint {
    x: f64,
    y: f64,
}

unsafe impl objc::Encode for NSPoint {
    fn encode() -> objc::Encoding {
        unsafe { objc::Encoding::from_str("{CGPoint=dd}") }
    }
}

/// Media keys are "system defined" NSEvents (subtype 8), posted through their CGEvent.
fn media_key(nx: i64, down: bool) {
    use objc::runtime::Object;
    use objc::{class, msg_send, sel, sel_impl};
    unsafe {
        let flags: u64 = if down { 0xA00 } else { 0xB00 };
        let data1: i64 = (nx << 16) | ((if down { 0xA } else { 0xB }) << 8);
        let nil: *mut Object = std::ptr::null_mut();
        let ev: *mut Object = msg_send![class!(NSEvent),
            otherEventWithType: 14u64
            location: NSPoint { x: 0.0, y: 0.0 }
            modifierFlags: flags
            timestamp: 0.0f64
            windowNumber: 0i64
            context: nil
            subtype: 8i16
            data1: data1
            data2: -1i64];
        if ev.is_null() {
            return;
        }
        let cg: *const c_void = msg_send![ev, CGEvent];
        if !cg.is_null() {
            CGEventPost(0, cg); // kCGHIDEventTap
        }
    }
}
