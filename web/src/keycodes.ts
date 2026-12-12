// QMK keycodes (VIA protocol 12 numbering) for the Keychron keymap editor: labels and the picker's catalogue.
import table from './qmk_keycodes.json';

export interface CustomKeycode {
  name: string | null;
  title: string | null;
  short: string | null;
}

const T = table as Record<string, {v: number; s: string}>;
export const KC = (name: string) => T[name]?.v ?? 0;

const byValue = new Map<number, string>();
for (const [name, e] of Object.entries(T)) {
  // Prefer the canonical KC_/QK_ name over range markers such as QK_BASIC.
  if (!byValue.has(e.v) || (byValue.get(e.v)!.match(/^QK_[A-Z]+$/) && !name.match(/^QK_[A-Z]+$/))) byValue.set(e.v, name);
}

// Friendly labels; anything missing falls back to the QMK short name without its prefix.
const PRETTY: Record<string, string> = {
  KC_NO: '', KC_TRNS: '▽', KC_ENT: 'Enter', KC_ESC: 'Esc', KC_BSPC: 'Backspace', KC_TAB: 'Tab', KC_SPC: 'Space',
  KC_MINS: '-', KC_EQL: '=', KC_LBRC: '[', KC_RBRC: ']', KC_BSLS: '\\', KC_NUHS: '#', KC_SCLN: ';', KC_QUOT: "'",
  KC_GRV: '`', KC_COMM: ',', KC_DOT: '.', KC_SLSH: '/', KC_CAPS: 'Caps Lock', KC_PSCR: 'Print Screen', KC_SCRL: 'Scroll Lock',
  KC_PAUS: 'Pause', KC_BRK: 'Pause', KC_INS: 'Insert', KC_HOME: 'Home', KC_PGUP: 'Page Up', KC_DEL: 'Delete', KC_END: 'End', KC_PGDN: 'Page Down',
  KC_RGHT: '→', KC_LEFT: '←', KC_DOWN: '↓', KC_UP: '↑', KC_NUM: 'Num Lock', KC_PSLS: 'Num /', KC_PAST: 'Num *', KC_PMNS: 'Num -',
  KC_PPLS: 'Num +', KC_PENT: 'Num Enter', KC_PDOT: 'Num .', KC_PEQL: 'Num =', KC_PCMM: 'Num ,', KC_NUBS: 'ISO \\', KC_APP: 'Menu',
  KC_LCTL: 'Left Ctrl', KC_LSFT: 'Left Shift', KC_LALT: 'Left Alt', KC_LGUI: 'Left Win', KC_RCTL: 'Right Ctrl', KC_RSFT: 'Right Shift',
  KC_RALT: 'Right Alt', KC_RGUI: 'Right Win', KC_MUTE: 'Mute', KC_VOLU: 'Volume Up', KC_VOLD: 'Volume Down', KC_MNXT: 'Next Track',
  KC_MPRV: 'Previous Track', KC_MSTP: 'Stop', KC_MPLY: 'Play/Pause', KC_MSEL: 'Media Select', KC_EJCT: 'Eject', KC_MAIL: 'Mail',
  KC_CALC: 'Calculator', KC_MYCM: 'My Computer', KC_WSCH: 'Web Search', KC_WHOM: 'Web Home', KC_WBAK: 'Web Back', KC_WFWD: 'Web Forward',
  KC_WSTP: 'Web Stop', KC_WREF: 'Web Refresh', KC_WFAV: 'Favorites', KC_MFFD: 'Fast Forward', KC_MRWD: 'Rewind', KC_BRIU: 'Brightness Up',
  KC_BRID: 'Brightness Down', KC_CPNL: 'Control Panel', KC_ASST: 'Assistant', KC_MCTL: 'Mission Control', KC_LPAD: 'Launchpad',
  KC_PWR: 'System Power', KC_SLEP: 'Sleep', KC_WAKE: 'Wake', KC_MS_U: 'Mouse ↑', KC_MS_D: 'Mouse ↓', KC_MS_L: 'Mouse ←', KC_MS_R: 'Mouse →',
  KC_BTN1: 'Mouse 1', KC_BTN2: 'Mouse 2', KC_BTN3: 'Mouse 3', KC_BTN4: 'Mouse 4', KC_BTN5: 'Mouse 5', KC_WH_U: 'Wheel ↑', KC_WH_D: 'Wheel ↓',
  KC_WH_L: 'Wheel ←', KC_WH_R: 'Wheel →', KC_ACL0: 'Mouse speed 0', KC_ACL1: 'Mouse speed 1', KC_ACL2: 'Mouse speed 2',
  QK_BOOT: 'Bootloader', QK_GESC: 'Esc / `', CW_TOGG: 'Caps Word', NK_TOGG: 'Toggle NKRO', QK_RBT: 'Reboot', EE_CLR: 'Clear EEPROM',
  RGB_TOG: 'Light on/off', RGB_MOD: 'Next effect', RGB_RMOD: 'Previous effect', RGB_HUI: 'Hue +', RGB_HUD: 'Hue -', RGB_SAI: 'Saturation +',
  RGB_SAD: 'Saturation -', RGB_VAI: 'Brightness +', RGB_VAD: 'Brightness -', RGB_SPI: 'Effect speed +', RGB_SPD: 'Effect speed -',
  BL_TOGG: 'Backlight on/off', BL_STEP: 'Backlight step', BL_UP: 'Backlight +', BL_DOWN: 'Backlight -', BL_ON: 'Backlight on', BL_OFF: 'Backlight off',
  BL_BRTG: 'Backlight breathing', KC_LCAP: 'Locking Caps', KC_LNUM: 'Locking Num', KC_LSCR: 'Locking Scroll',
};

const MOD_NAMES: [number, string][] = [
  [0x01, 'Ctrl'],
  [0x02, 'Shift'],
  [0x04, 'Alt'],
  [0x08, 'Win'],
];
export function modsLabel(mods: number): string {
  const side = mods & 0x10 ? 'R' : '';
  return MOD_NAMES.filter(([b]) => mods & b)
    .map(([, n]) => side + n)
    .join('+');
}

function basicName(code: number): string | null {
  const name = byValue.get(code);
  if (!name) return null;
  const e = T[name];
  return e?.s ?? name;
}

function prettyShort(short: string): string {
  if (short in PRETTY) return PRETTY[short];
  return short.replace(/^(KC|QK|RGB|BL)_/, '').replace(/^P(\d)$/, 'Num $1');
}

/** Label for any keycode, e.g. "A", "Ctrl+C", "Hold L1 / Space", "Macro 3". */
export function keyLabel(code: number, custom: CustomKeycode[] = []): string {
  if (code === 0) return '';
  if (code === 1) return '▽';
  if (code <= 0xff) {
    const s = basicName(code);
    return s ? prettyShort(s) : `0x${code.toString(16).padStart(4, '0')}`;
  }
  if (code >= 0x0100 && code <= 0x1fff) return `${modsLabel(code >> 8)}+${keyLabel(code & 0xff)}`;
  if (code >= 0x2000 && code <= 0x3fff) return `Hold ${modsLabel((code >> 8) & 0x1f)} / ${keyLabel(code & 0xff)}`;
  if (code >= 0x4000 && code <= 0x4fff) return `Hold L${(code >> 8) & 0x0f} / ${keyLabel(code & 0xff)}`;
  if (code >= 0x5000 && code <= 0x51ff) return `L${(code >> 5) & 0x0f} + ${modsLabel(code & 0x1f)}`;
  if (code >= 0x5200 && code <= 0x521f) return `TO L${code & 0x1f}`;
  if (code >= 0x5220 && code <= 0x523f) return `MO L${code & 0x1f}`;
  if (code >= 0x5240 && code <= 0x525f) return `Default L${code & 0x1f}`;
  if (code >= 0x5260 && code <= 0x527f) return `Toggle L${code & 0x1f}`;
  if (code >= 0x5280 && code <= 0x529f) return `One-shot L${code & 0x1f}`;
  if (code >= 0x52a0 && code <= 0x52bf) return `One-shot ${modsLabel(code & 0x1f)}`;
  if (code >= 0x52c0 && code <= 0x52df) return `Tap-toggle L${code & 0x1f}`;
  if (code >= 0x7700 && code <= 0x777f) return `Macro ${code - 0x7700}`;
  if (code >= 0x7e00 && code <= 0x7e3f) {
    const c = custom[code - 0x7e00];
    return c ? c.short || c.name || `KB ${code - 0x7e00}` : `KB ${code - 0x7e00}`;
  }
  const s = basicName(code);
  return s ? prettyShort(s) : `0x${code.toString(16).padStart(4, '0')}`;
}

const CAP: Record<string, string> = {
  'Left Shift': 'Shift', 'Right Shift': 'Shift', 'Left Ctrl': 'Ctrl', 'Right Ctrl': 'Ctrl', 'Left Alt': 'Alt', 'Right Alt': 'Alt',
  'Left Win': 'Win', 'Right Win': 'Win', 'Caps Lock': 'Caps', 'Backspace': 'Bksp', 'Print Screen': 'PrtSc', 'Scroll Lock': 'ScrLk',
  'Page Up': 'PgUp', 'Page Down': 'PgDn', 'Insert': 'Ins', 'Delete': 'Del', 'Num Lock': 'NumLk', 'Num Enter': 'Enter',
  'Volume Up': 'Vol +', 'Volume Down': 'Vol −', 'Play/Pause': 'Play', 'Next Track': 'Next', 'Previous Track': 'Prev',
  'Brightness Up': 'Bri +', 'Brightness Down': 'Bri −', 'Mission Control': 'Mission', 'Light on/off': 'RGB', 'Next effect': 'RGB →',
  'Previous effect': 'RGB ←', 'Brightness +': 'RGB +', 'Brightness -': 'RGB −',
};

/** Short label that fits on a keycap. */
export function capLabel(code: number, custom: CustomKeycode[] = []): string {
  const l = keyLabel(code, custom);
  return CAP[l] ?? l.replace(/^Num (\d|\.)$/, '$1');
}

/** Longer description for tooltips. */
export function keyTitle(code: number, custom: CustomKeycode[] = []): string {
  if (code === 0) return 'No action';
  if (code === 1) return 'Transparent: does what the layer below does';
  if (code >= 0x5220 && code <= 0x523f) return `Layer ${code & 0x1f} while held`;
  if (code >= 0x7e00 && code <= 0x7e3f) {
    const c = custom[code - 0x7e00];
    return c?.title || c?.name || keyLabel(code, custom);
  }
  return keyLabel(code, custom);
}

export interface PickItem {
  code: number;
  label: string;
  title?: string;
}

const names = (...n: string[]): PickItem[] => n.filter(x => x in T).map(x => ({code: T[x].v, label: keyLabel(T[x].v), title: x}));

const LETTERS = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ'.split('').map(c => `KC_${c}`);
const DIGITS = '1234567890'.split('').map(c => `KC_${c}`);
const FKEYS = Array.from({length: 24}, (_, i) => `KC_F${i + 1}`);

export function catalogue(layers: number, macros: number, custom: CustomKeycode[]): {id: string; label: string; items: PickItem[]}[] {
  const L = Array.from({length: Math.max(1, layers)}, (_, i) => i);
  return [
    {
      id: 'basic',
      label: 'Basic',
      items: [
        ...names('KC_NO', 'KC_TRANSPARENT', 'KC_ESCAPE'),
        ...names(...LETTERS),
        ...names(...DIGITS),
        ...names('KC_ENTER', 'KC_BACKSPACE', 'KC_TAB', 'KC_SPACE', 'KC_MINUS', 'KC_EQUAL', 'KC_LEFT_BRACKET', 'KC_RIGHT_BRACKET', 'KC_BACKSLASH', 'KC_SEMICOLON', 'KC_QUOTE', 'KC_GRAVE', 'KC_COMMA', 'KC_DOT', 'KC_SLASH', 'KC_NONUS_HASH', 'KC_NONUS_BACKSLASH', 'KC_CAPS_LOCK'),
        ...names('KC_LEFT_CTRL', 'KC_LEFT_SHIFT', 'KC_LEFT_ALT', 'KC_LEFT_GUI', 'KC_RIGHT_CTRL', 'KC_RIGHT_SHIFT', 'KC_RIGHT_ALT', 'KC_RIGHT_GUI', 'KC_APPLICATION'),
        ...names('KC_PRINT_SCREEN', 'KC_SCROLL_LOCK', 'KC_PAUSE', 'KC_INSERT', 'KC_HOME', 'KC_PAGE_UP', 'KC_DELETE', 'KC_END', 'KC_PAGE_DOWN', 'KC_UP', 'KC_DOWN', 'KC_LEFT', 'KC_RIGHT'),
      ],
    },
    {id: 'fn', label: 'F-keys', items: names(...FKEYS)},
    {
      id: 'numpad',
      label: 'Numpad',
      items: names('KC_NUM_LOCK', 'KC_KP_SLASH', 'KC_KP_ASTERISK', 'KC_KP_MINUS', 'KC_KP_PLUS', 'KC_KP_ENTER', ...'1234567890'.split('').map(c => `KC_KP_${c}`), 'KC_KP_DOT', 'KC_KP_EQUAL', 'KC_KP_COMMA'),
    },
    {
      id: 'media',
      label: 'Media',
      items: names('KC_AUDIO_MUTE', 'KC_AUDIO_VOL_UP', 'KC_AUDIO_VOL_DOWN', 'KC_MEDIA_PLAY_PAUSE', 'KC_MEDIA_NEXT_TRACK', 'KC_MEDIA_PREV_TRACK', 'KC_MEDIA_STOP', 'KC_MEDIA_FAST_FORWARD', 'KC_MEDIA_REWIND', 'KC_MEDIA_EJECT', 'KC_BRIGHTNESS_UP', 'KC_BRIGHTNESS_DOWN', 'KC_CALCULATOR', 'KC_MAIL', 'KC_MY_COMPUTER', 'KC_WWW_SEARCH', 'KC_WWW_HOME', 'KC_WWW_BACK', 'KC_WWW_FORWARD', 'KC_WWW_REFRESH', 'KC_WWW_FAVORITES', 'KC_CONTROL_PANEL', 'KC_ASSISTANT', 'KC_MISSION_CONTROL', 'KC_LAUNCHPAD', 'KC_SYSTEM_SLEEP', 'KC_SYSTEM_WAKE', 'KC_SYSTEM_POWER'),
    },
    {
      id: 'mouse',
      label: 'Mouse',
      items: names('KC_MS_UP', 'KC_MS_DOWN', 'KC_MS_LEFT', 'KC_MS_RIGHT', 'KC_MS_BTN1', 'KC_MS_BTN2', 'KC_MS_BTN3', 'KC_MS_BTN4', 'KC_MS_BTN5', 'KC_MS_WH_UP', 'KC_MS_WH_DOWN', 'KC_MS_WH_LEFT', 'KC_MS_WH_RIGHT', 'KC_MS_ACCEL0', 'KC_MS_ACCEL1', 'KC_MS_ACCEL2'),
    },
    {
      id: 'layers',
      label: 'Layers',
      items: [
        ...L.map(l => ({code: 0x5220 | l, label: `MO L${l}`, title: `Layer ${l} while held`})),
        ...L.map(l => ({code: 0x5260 | l, label: `Toggle L${l}`, title: `Turn layer ${l} on or off`})),
        ...L.map(l => ({code: 0x5200 | l, label: `TO L${l}`, title: `Switch to layer ${l}`})),
        ...L.map(l => ({code: 0x52c0 | l, label: `Tap-toggle L${l}`, title: `Hold for layer ${l}, tap twice to lock it`})),
        ...L.map(l => ({code: 0x5280 | l, label: `One-shot L${l}`, title: `Layer ${l} for the next key`})),
        ...L.map(l => ({code: 0x5240 | l, label: `Default L${l}`, title: `Make layer ${l} the default`})),
      ],
    },
    {
      id: 'lighting',
      label: 'Lighting',
      items: names('RGB_TOG', 'RGB_MOD', 'RGB_RMOD', 'RGB_VAI', 'RGB_VAD', 'RGB_HUI', 'RGB_HUD', 'RGB_SAI', 'RGB_SAD', 'RGB_SPI', 'RGB_SPD', 'QK_BACKLIGHT_TOGGLE', 'QK_BACKLIGHT_STEP', 'QK_BACKLIGHT_UP', 'QK_BACKLIGHT_DOWN', 'QK_BACKLIGHT_TOGGLE_BREATHING'),
    },
    ...(macros > 0 ? [{id: 'macros', label: 'Macros', items: Array.from({length: macros}, (_, i) => ({code: 0x7700 + i, label: `Macro ${i}`}))}] : []),
    ...(custom.length > 0
      ? [{id: 'keychron', label: 'Keychron', items: custom.map((c, i) => ({code: 0x7e00 + i, label: c.short || c.name || `KB ${i}`, title: c.title || c.name || undefined}))}]
      : []),
    {
      id: 'special',
      label: 'Special',
      items: names('QK_GRAVE_ESCAPE', 'QK_CAPS_WORD_TOGGLE', 'QK_MAGIC_TOGGLE_NKRO', 'KC_LOCKING_CAPS_LOCK', 'KC_LOCKING_NUM_LOCK', 'KC_LOCKING_SCROLL_LOCK', 'KC_INTERNATIONAL_1', 'KC_INTERNATIONAL_2', 'KC_INTERNATIONAL_3', 'KC_INTERNATIONAL_4', 'KC_INTERNATIONAL_5', 'KC_LANGUAGE_1', 'KC_LANGUAGE_2', 'QK_BOOTLOADER', 'QK_REBOOT', 'QK_CLEAR_EEPROM'),
    },
  ];
}

/** Basic keys (0x04-0xE7) for the combination builder and macros. */
export function basicKeys(): PickItem[] {
  const out: PickItem[] = [];
  for (let c = 0x04; c <= 0xe7; c++) {
    const n = byValue.get(c);
    if (n && !n.match(/^QK_/)) out.push({code: c, label: keyLabel(c), title: n});
  }
  return out;
}

// ---------------------------------------------------------------- macros (VIA/QMK dynamic macro format)

export type MacroAction = {kind: 'text'; text: string} | {kind: 'tap' | 'down' | 'up'; code: number} | {kind: 'delay'; ms: number};

export function parseMacro(bytes: number[]): MacroAction[] {
  const out: MacroAction[] = [];
  let text = '';
  const flush = () => {
    if (text) out.push({kind: 'text', text});
    text = '';
  };
  for (let i = 0; i < bytes.length; i++) {
    const b = bytes[i];
    if (b === 1 && i + 1 < bytes.length) {
      flush();
      const op = bytes[++i];
      if (op >= 1 && op <= 3 && i + 1 < bytes.length) out.push({kind: op === 1 ? 'tap' : op === 2 ? 'down' : 'up', code: bytes[++i]});
      else if (op === 4) {
        let digits = '';
        while (i + 1 < bytes.length && bytes[i + 1] !== 0x7c) digits += String.fromCharCode(bytes[++i]);
        i++; // the '|'
        out.push({kind: 'delay', ms: Number(digits) || 0});
      }
    } else if (b >= 0x20 && b < 0x7f) text += String.fromCharCode(b);
    else if (b === 0x0a || b === 0x09) text += String.fromCharCode(b);
  }
  flush();
  return out;
}

export function serializeMacro(actions: MacroAction[]): number[] {
  const out: number[] = [];
  for (const a of actions) {
    if (a.kind === 'text') for (const ch of a.text) {
      const c = ch.charCodeAt(0);
      if ((c >= 0x20 && c < 0x7f) || c === 0x0a || c === 0x09) out.push(c);
    }
    else if (a.kind === 'delay') {
      out.push(1, 4, ...String(Math.max(0, Math.min(9999, Math.round(a.ms)))).split('').map(c => c.charCodeAt(0)), 0x7c);
    } else if (a.code > 0 && a.code <= 0xff) out.push(1, a.kind === 'tap' ? 1 : a.kind === 'down' ? 2 : 3, a.code);
  }
  return out;
}
