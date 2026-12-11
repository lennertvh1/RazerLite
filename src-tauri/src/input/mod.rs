//! Button remapping: which button does what, and the per-OS hook that makes it happen.
//! Key names follow .NET's System.Windows.Forms.Keys (e.g. "D1", "OemMinus", "F5"), the
//! format the Windows version stored in settings.ini, so mappings carry over.

use std::fmt;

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

// The OS-specific parts arrive in the next milestone; until then remapping reports itself inactive.
pub type Handler = std::sync::Arc<dyn Fn(MouseBtn, bool) -> bool + Send + Sync>;

/// Starts the button hook. Returns false when remapping isn't available on this system.
pub fn start_hook(_handler: Handler) -> bool {
    false
}

pub fn send_combo(_c: &KeyCombo, _down: bool) {}

pub fn run_action(_k: ActionKind, _down: bool) {}
