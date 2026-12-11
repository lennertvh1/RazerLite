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

export interface Device {
  key: string;
  name: string;
  type: 'mouse' | 'keyboard' | 'mousemat' | 'accessory' | 'headset';
  connection: string;
  pid: string;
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

export interface AppState {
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
  hookActive: boolean;
  update?: UpdateInfo;
}

export interface ApiResult {
  ok: boolean;
  message: string;
  state?: AppState;
}

// The tray app opens this page as http://127.0.0.1:<port>/#t=<token>.
const token = new URLSearchParams(window.location.hash.slice(1)).get('t') ?? '';

export async function getState(): Promise<AppState> {
  const r = await fetch('/api/state', {headers: {'X-Token': token}});
  if (!r.ok) throw new Error(r.status === 401 ? 'Session expired. Reopen RazerLite from the tray.' : `HTTP ${r.status}`);
  return r.json();
}

export async function post(path: string, body: object = {}): Promise<ApiResult> {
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
