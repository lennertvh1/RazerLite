//! Windows: a low-level mouse hook on its own thread, and SendInput for keys and clicks.

use super::{lookup, ActionKind, Handler, KeyCombo, MouseBtn, MODS};
use std::sync::mpsc::channel;
use std::sync::OnceLock;
use std::time::Duration;
use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP,
    MAPVK_VK_TO_VSC, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_RIGHTDOWN,
    MOUSEEVENTF_RIGHTUP, MOUSEINPUT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, SetWindowsHookExW, TranslateMessage, LLMHF_INJECTED, MSG, MSLLHOOKSTRUCT, WH_MOUSE_LL,
    WM_MBUTTONDOWN, WM_MBUTTONUP, WM_XBUTTONDOWN, WM_XBUTTONUP,
};

static HANDLER: OnceLock<Handler> = OnceLock::new();

unsafe extern "system" fn hook_proc(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code >= 0 {
        let s = &*(l as *const MSLLHOOKSTRUCT);
        if s.flags & LLMHF_INJECTED == 0 {
            let msg = w as u32;
            let hit = match msg {
                WM_MBUTTONDOWN => Some((MouseBtn::Middle, true)),
                WM_MBUTTONUP => Some((MouseBtn::Middle, false)),
                WM_XBUTTONDOWN | WM_XBUTTONUP => match (s.mouseData >> 16) & 0xFFFF {
                    1 => Some((MouseBtn::Back, msg == WM_XBUTTONDOWN)),
                    2 => Some((MouseBtn::Forward, msg == WM_XBUTTONDOWN)),
                    _ => None,
                },
                _ => None,
            };
            if let (Some((b, down)), Some(h)) = (hit, HANDLER.get()) {
                if h(b, down) {
                    return 1; // swallow
                }
            }
        }
    }
    CallNextHookEx(std::ptr::null_mut(), code, w, l)
}

pub fn start_hook(handler: Handler) -> bool {
    if HANDLER.set(handler).is_err() {
        return true;
    }
    let (tx, rx) = channel();
    std::thread::Builder::new()
        .name("hook".into())
        .spawn(move || unsafe {
            let hook = SetWindowsHookExW(WH_MOUSE_LL, Some(hook_proc), GetModuleHandleW(std::ptr::null()), 0);
            let _ = tx.send(!hook.is_null());
            if hook.is_null() {
                return;
            }
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        })
        .ok();
    let ok = rx.recv_timeout(Duration::from_secs(3)).unwrap_or(false);
    if !ok {
        super::set_hook_problem(Some("Windows refused the mouse hook.".into()));
    }
    ok
}

const EXTENDED: [u16; 12] = [0x2D, 0x2E, 0x24, 0x23, 0x21, 0x22, 0x25, 0x26, 0x27, 0x28, 0x6F, 0x5B];

fn key(vk: u16, up: bool) -> INPUT {
    let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } as u16;
    let mut flags = if up { KEYEVENTF_KEYUP } else { 0 };
    if EXTENDED.contains(&vk) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 } } }
}

fn mouse(flags: u32) -> INPUT {
    INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } } }
}

fn send(inputs: &[INPUT]) {
    if !inputs.is_empty() {
        unsafe { SendInput(inputs.len() as u32, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
    }
}

pub struct Output;

impl Output {
    pub fn new() -> Output {
        Output
    }

    pub fn combo(&mut self, c: &KeyCombo, down: bool) {
        let Some((vk, _, _)) = c.key.as_deref().and_then(lookup) else { return };
        let mods: Vec<u16> = [c.ctrl, c.alt, c.shift, c.win].iter().zip(MODS.iter()).filter(|(on, _)| **on).map(|(_, m)| m.0).collect();
        let mut v = Vec::new();
        if down {
            v.extend(mods.iter().map(|m| key(*m, false)));
            v.push(key(vk, false));
        } else {
            v.push(key(vk, true));
            v.extend(mods.iter().rev().map(|m| key(*m, true)));
        }
        send(&v);
    }

    pub fn action(&mut self, k: ActionKind, down: bool) {
        let click = |d: u32, u: u32| if down { d } else { u };
        match k {
            ActionKind::LeftClick => send(&[mouse(click(MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP))]),
            ActionKind::RightClick => send(&[mouse(click(MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP))]),
            ActionKind::MiddleClick => send(&[mouse(click(MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP))]),
            _ if !down => {}
            ActionKind::DoubleClick => send(&[
                mouse(MOUSEEVENTF_LEFTDOWN),
                mouse(MOUSEEVENTF_LEFTUP),
                mouse(MOUSEEVENTF_LEFTDOWN),
                mouse(MOUSEEVENTF_LEFTUP),
            ]),
            _ => {
                let vk = match k {
                    ActionKind::BrowserBack => 0xA6,
                    ActionKind::BrowserForward => 0xA7,
                    ActionKind::PlayPause => 0xB3,
                    ActionKind::NextTrack => 0xB0,
                    ActionKind::PrevTrack => 0xB1,
                    ActionKind::VolumeUp => 0xAF,
                    ActionKind::VolumeDown => 0xAE,
                    ActionKind::Mute => 0xAD,
                    _ => return,
                };
                send(&[key(vk, false), key(vk, true)]);
            }
        }
    }
}
