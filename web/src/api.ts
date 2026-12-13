export type ButtonId = 'Back' | 'Forward' | 'Middle';

export interface ButtonMap {
  action: string;
  keys: string;
}

export interface Zone {
  id: string;
  label: string;
  effects: string[];
  hasBrightness: boolean;
  brightness: number;
  effect: string;
  color1: string;
  color2: string;
  variant: 'single' | 'dual' | 'random';
  speed: number;
  direction: number;
}

export interface ViaControl {
  name: string;
  label: string | null;
  group: string;
  type: 'range' | 'dropdown' | 'color' | 'toggle' | string;
  options: unknown;
  showIf: string | null;
  value: number | [number, number];
}

export interface ViaKeyboard {
  rows: number;
  cols: number;
  layers: number;
  /** layers × rows × cols */
  keymap: number[];
  /** per layer, per encoder: [counter-clockwise, clockwise] */
  encoders: [number, number][][];
  /** [x, y, w, h, row, col, encoder, r?, rx?, ry?] in key units */
  keys: number[][];
  custom: {name: string | null; title: string | null; short: string | null}[];
  macros: number[][];
  macroSize: number;
  keychron: {
    debounce: {type: number; time: number} | null;
    nkro: boolean | null;
    rate: {div: number; mask: number} | null;
    lpm: {backlight: number; idle: number} | null;
  };
}

export interface EqBand {
  type: number;
  freq: number;
  gain: number;
  q: number;
}

export interface EqPreset {
  name: string;
  bands: EqBand[];
}

export interface HeadsetState {
  connected: boolean;
  eqSlot: number;
  lightOn: boolean;
  micMuted: boolean;
  boomMic: boolean;
  sidetone: number;
  noiseCancelling: boolean;
  viaDongle: boolean;
  eq?: EqPreset[];
}

export interface Device {
  key: string;
  name: string;
  brand?: string;
  /** The audio mixer plays on this device. */
  audioLinked?: boolean;
  via?: {protocol: number; controls: ViaControl[]; keyboard?: ViaKeyboard};
  headset?: HeadsetState;
  type: 'mouse' | 'keyboard' | 'mousemat' | 'accessory' | 'headset';
  connection: string;
  pid: string;
  vid?: string;
  responsive: boolean;
  firmware: string | null;
  battery: number;
  charging: boolean;
  caps: {
    dpi: boolean;
    dpiMax: number;
    stages: boolean;
    polling: boolean;
    pollRates: number[];
    idle: boolean;
    battery: boolean;
  };
  dpi: number;
  stages: number[];
  activeStage: number;
  polling: number;
  idleSeconds: number;
  zones: Zone[];
}

export interface UpdateInfo {
  current: string;
  latest: string | null;
  available: boolean;
  notes: string | null;
  url: string;
  error: string | null;
  checked: string | null;
  installing: boolean;
  isDevBuild: boolean;
  latestIsDev: boolean;
  switchToStable: boolean;
}

export interface AudioEndpoint {
  id: string;
  name: string;
  cable: 'game' | 'chat' | 'media' | null;
  isDefault: boolean;
  usb: string | null;
}

export interface AudioChannel {
  id: 'game' | 'chat' | 'media';
  name: string;
  endpoint: string;
  volume: number;
  muted: boolean;
  peak: number;
  apps: string[];
  mode: 'device' | 'apps' | 'none';
}

export interface AudioState {
  supported: boolean;
  needsDrivers: boolean;
  enabled: boolean;
  running: boolean;
  error: string | null;
  task: {busy: boolean; message: string} | null;
  chatmix: number;
  setDefaults: boolean;
  output: string;
  outputResolved: string | null;
  missing: string[];
  cables: string[];
  apps: string[];
  channels: AudioChannel[];
  endpoints: AudioEndpoint[];
}

export interface AppState {
  audio?: AudioState;
  version: string;
  demo: boolean;
  error: string | null;
  devices: Device[];
  unsupported: string[];
  buttons: Record<ButtonId, ButtonMap>;
  sniperDpi: number;
  autostart: boolean;
  reapply: boolean;
  autoUpdate: boolean;
  devChannel: boolean;
  platform?: 'windows' | 'macos' | 'linux';
  hookActive: boolean;
  hookProblem?: string | null;
  update?: UpdateInfo;
}

export interface ApiResult {
  ok: boolean;
  message: string;
  state?: AppState;
}

import {invoke, isTauri} from '@tauri-apps/api/core';

// Two hosts run this UI:
//  * the Tauri app (Windows, macOS, Linux): calls the Rust engine through `invoke`
//  * the classic Windows exe: serves it at http://127.0.0.1:<port>/#t=<token>
const inTauri = isTauri();
const token = new URLSearchParams(window.location.hash.slice(1)).get('t') ?? '';

export async function getState(): Promise<AppState> {
  if (inTauri) return invoke<AppState>('api', {path: 'state', body: {}});
  const r = await fetch('/api/state', {headers: {'X-Token': token}});
  if (!r.ok) throw new Error(r.status === 401 ? 'Session expired. Reopen RazerLite from the tray.' : `HTTP ${r.status}`);
  return r.json();
}

export async function post(path: string, body: object = {}): Promise<ApiResult> {
  if (inTauri) {
    try {
      return await invoke<ApiResult>('api', {path, body});
    } catch (e) {
      return {ok: false, message: String(e)};
    }
  }
  try {
    const r = await fetch(`/api/${path}`, {
      method: 'POST',
      headers: {'X-Token': token, 'Content-Type': 'application/json'},
      body: JSON.stringify(body),
    });
    return await r.json();
  } catch {
    return {ok: false, message: "Can't reach RazerLite. Is it still running in the tray?"};
  }
}
