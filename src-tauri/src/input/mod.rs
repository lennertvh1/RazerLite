//! Button remapping: which button does what, and the per-OS hook that makes it happen.
//! Key names follow .NET's System.Windows.Forms.Keys (e.g. "D1", "OemMinus", "F5"), the
//! format the Windows version stored in settings.ini, so mappings carry over.

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex, OnceLock};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(target_os = "macos")]
use macos as platform;
#[cfg(windows)]
use windows as platform;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MouseBtn {
    Middle,
    Back,
    Forward,
}

impl MouseBtn {
    pub const ALL: [MouseBtn; 3] = [MouseBtn::Middle, MouseBtn::Back, MouseBtn::Forward];
    pub fn name(self) -> &'static str {
        match self {
            MouseBtn::Middle => "Middle",
            MouseBtn::Back => "Back",
            MouseBtn::Forward => "Forward",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            MouseBtn::Middle => "the wheel click",
            MouseBtn::Back => "the back side button",
            MouseBtn::Forward => "the front side button",
        }
    }
}

macro_rules! actions {
    ($($v:ident),*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum ActionKind { $($v),* }
        impl ActionKind {
            pub fn name(self) -> &'static str { match self { $(ActionKind::$v => stringify!($v)),* } }
            pub fn parse(s: &str) -> ActionKind { match s { $(stringify!($v) => ActionKind::$v,)* _ => ActionKind::Default } }
        }
    };
}
actions!(
    Default, Disabled, KeyCombo, BrowserBack, BrowserForward, PlayPause, NextTrack, PrevTrack, VolumeUp, VolumeDown, Mute,
    DpiCycle, DpiUp, DpiDown, Sniper, LeftClick, RightClick, MiddleClick, DoubleClick
);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyCombo {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    pub key: Option<String>,
}

impl KeyCombo {
    pub fn parse(s: &str) -> KeyCombo {
        let mut c = KeyCombo::default();
        for part in s.split('+').map(str::trim).filter(|p| !p.is_empty()) {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" => c.ctrl = true,
                "alt" => c.alt = true,
                "shift" => c.shift = true,
                "win" => c.win = true,
                _ => c.key = Some(part.to_string()),
            }
        }
        c
    }
}

impl fmt::Display for KeyCombo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Some(key) = &self.key else { return Ok(()) };
        let mut parts = Vec::new();
        if self.ctrl {
            parts.push("Ctrl");
        }
        if self.alt {
            parts.push("Alt");
        }
        if self.shift {
            parts.push("Shift");
        }
        if self.win {
            parts.push("Win");
        }
        parts.push(key);
        write!(f, "{}", parts.join("+"))
    }
}

// ------------------------------------------------------------------ key table
// name (System.Windows.Forms.Keys), Windows virtual key, macOS virtual keycode, Linux KEY_* code.
// u16::MAX means "no such key here".
const NONE: u16 = u16::MAX;
#[rustfmt::skip]
pub(crate) const KEYS: &[(&str, u16, u16, u16)] = &[
    ("A",0x41,0x00,30),("B",0x42,0x0B,48),("C",0x43,0x08,46),("D",0x44,0x02,32),("E",0x45,0x0E,18),("F",0x46,0x03,33),
    ("G",0x47,0x05,34),("H",0x48,0x04,35),("I",0x49,0x22,23),("J",0x4A,0x26,36),("K",0x4B,0x28,37),("L",0x4C,0x25,38),
    ("M",0x4D,0x2E,50),("N",0x4E,0x2D,49),("O",0x4F,0x1F,24),("P",0x50,0x23,25),("Q",0x51,0x0C,16),("R",0x52,0x0F,19),
    ("S",0x53,0x01,31),("T",0x54,0x11,20),("U",0x55,0x20,22),("V",0x56,0x09,47),("W",0x57,0x0D,17),("X",0x58,0x07,45),
    ("Y",0x59,0x10,21),("Z",0x5A,0x06,44),
    ("D0",0x30,0x1D,11),("D1",0x31,0x12,2),("D2",0x32,0x13,3),("D3",0x33,0x14,4),("D4",0x34,0x15,5),
    ("D5",0x35,0x17,6),("D6",0x36,0x16,7),("D7",0x37,0x1A,8),("D8",0x38,0x1C,9),("D9",0x39,0x19,10),
    ("F1",0x70,0x7A,59),("F2",0x71,0x78,60),("F3",0x72,0x63,61),("F4",0x73,0x76,62),("F5",0x74,0x60,63),("F6",0x75,0x61,64),
    ("F7",0x76,0x62,65),("F8",0x77,0x64,66),("F9",0x78,0x65,67),("F10",0x79,0x6D,68),("F11",0x7A,0x67,87),("F12",0x7B,0x6F,88),
    ("F13",0x7C,0x69,183),("F14",0x7D,0x6B,184),("F15",0x7E,0x71,185),("F16",0x7F,0x6A,186),("F17",0x80,0x40,187),("F18",0x81,0x4F,188),
    ("F19",0x82,0x50,189),("F20",0x83,0x5A,190),("F21",0x84,NONE,191),("F22",0x85,NONE,192),("F23",0x86,NONE,193),("F24",0x87,NONE,194),
    ("Space",0x20,0x31,57),("Enter",0x0D,0x24,28),("Return",0x0D,0x24,28),("Tab",0x09,0x30,15),("Escape",0x1B,0x35,1),("Back",0x08,0x33,14),
    ("Delete",0x2E,0x75,111),("Insert",0x2D,0x72,110),("Home",0x24,0x73,102),("End",0x23,0x77,107),("PageUp",0x21,0x74,104),("PageDown",0x22,0x79,109),
    ("Next",0x22,0x79,109),("Prior",0x21,0x74,104),
    ("Left",0x25,0x7B,105),("Right",0x27,0x7C,106),("Up",0x26,0x7E,103),("Down",0x28,0x7D,108),
    ("OemMinus",0xBD,0x1B,12),("Oemplus",0xBB,0x18,13),("Oemcomma",0xBC,0x2B,51),("OemPeriod",0xBE,0x2F,52),("OemQuestion",0xBF,0x2C,53),
    ("Oemtilde",0xC0,0x32,41),("OemOpenBrackets",0xDB,0x21,26),("OemCloseBrackets",0xDD,0x1E,27),("OemPipe",0xDC,0x2A,43),
    ("OemSemicolon",0xBA,0x29,39),("OemQuotes",0xDE,0x27,40),("OemBackslash",0xE2,0x0A,86),
    ("PrintScreen",0x2C,0x69,99),("Pause",0x13,NONE,119),("Scroll",0x91,NONE,70),("CapsLock",0x14,0x39,58),("Apps",0x5D,NONE,127),
    ("NumPad0",0x60,0x52,82),("NumPad1",0x61,0x53,79),("NumPad2",0x62,0x54,80),("NumPad3",0x63,0x55,81),("NumPad4",0x64,0x56,75),
    ("NumPad5",0x65,0x57,76),("NumPad6",0x66,0x58,77),("NumPad7",0x67,0x59,71),("NumPad8",0x68,0x5B,72),("NumPad9",0x69,0x5C,73),
    ("Add",0x6B,0x45,78),("Subtract",0x6D,0x4E,74),("Multiply",0x6A,0x43,55),("Divide",0x6F,0x4B,98),("Decimal",0x6E,0x41,83),
];

/// Modifier keys: Ctrl, Alt, Shift, Win (Command on macOS, Super on Linux).
#[allow(dead_code)]
pub(crate) const MODS: [(u16, u16, u16); 4] = [(0xA2, 0x3B, 29), (0xA4, 0x3A, 56), (0xA0, 0x38, 42), (0x5B, 0x37, 125)];

#[allow(dead_code)]
pub(crate) fn lookup(name: &str) -> Option<(u16, u16, u16)> {
    KEYS.iter().find(|k| k.0.eq_ignore_ascii_case(name)).map(|k| (k.1, k.2, k.3))
}

// ------------------------------------------------------------------ hook + output

pub type Handler = Arc<dyn Fn(MouseBtn, bool) -> bool + Send + Sync>;

/// Whether any button has a non-default action. Linux only takes over the mouse while this is true.
static REMAP_ACTIVE: AtomicBool = AtomicBool::new(false);

pub fn set_remap_active(on: bool) {
    REMAP_ACTIVE.store(on, Ordering::Relaxed);
}

#[allow(dead_code)]
pub(crate) fn remap_active() -> bool {
    REMAP_ACTIVE.load(Ordering::Relaxed)
}

/// Why remapping is off, if it is (shown in the UI).
static HOOK_PROBLEM: Mutex<Option<String>> = Mutex::new(None);

pub fn hook_problem() -> Option<String> {
    HOOK_PROBLEM.lock().ok().and_then(|g| g.clone())
}

#[allow(dead_code)]
pub(crate) fn set_hook_problem(p: Option<String>) {
    if let Ok(mut g) = HOOK_PROBLEM.lock() {
        *g = p;
    }
}

/// Starts the button hook. Returns false when remapping isn't available on this system.
pub fn start_hook(handler: Handler) -> bool {
    platform::start_hook(handler)
}

enum Emit {
    Combo(KeyCombo, bool),
    Action(ActionKind, bool),
}

/// Keys and clicks are sent from their own thread, never from inside the hook callback.
fn output() -> &'static Sender<Emit> {
    static TX: OnceLock<Sender<Emit>> = OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = channel::<Emit>();
        std::thread::Builder::new()
            .name("input-out".into())
            .spawn(move || {
                let mut out = platform::Output::new();
                for e in rx {
                    match e {
                        Emit::Combo(c, down) => out.combo(&c, down),
                        Emit::Action(k, down) => out.action(k, down),
                    }
                }
            })
            .expect("input thread");
        tx
    })
}

pub fn send_combo(c: &KeyCombo, down: bool) {
    let _ = output().send(Emit::Combo(c.clone(), down));
}

pub fn run_action(k: ActionKind, down: bool) {
    let _ = output().send(Emit::Action(k, down));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combos_round_trip() {
        let c = KeyCombo::parse("Ctrl+Shift+F5");
        assert!(c.ctrl && c.shift && !c.alt);
        assert_eq!(c.key.as_deref(), Some("F5"));
        assert_eq!(c.to_string(), "Ctrl+Shift+F5");
        assert_eq!(ActionKind::parse("DpiCycle"), ActionKind::DpiCycle);
        assert_eq!(ActionKind::parse("nonsense"), ActionKind::Default);
    }

    #[test]
    fn key_table_is_consistent() {
        // Every key the UI can capture must exist on Windows and Linux.
        for name in ["A", "Z", "D0", "D9", "F1", "F12", "F24", "Space", "Enter", "Back", "Left", "OemMinus", "NumPad5", "Add"] {
            let (w, _, l) = lookup(name).unwrap_or_else(|| panic!("{name} missing"));
            assert!(w != NONE && l != NONE, "{name}");
        }
    }
}
