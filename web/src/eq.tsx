// Parametric EQ editor for the Fractal Scape: up to five bands per preset, previewed live on the
// headset while you edit, stored when you press Save.
import {useEffect, useMemo, useRef, useState} from 'react';
import {VStack, HStack, StackItem} from '@astryxdesign/core/Layout';
import {Text} from '@astryxdesign/core/Text';
import {NumberInput} from '@astryxdesign/core/NumberInput';
import {Selector} from '@astryxdesign/core/Selector';
import {Button} from '@astryxdesign/core/Button';
import {TextInput} from '@astryxdesign/core/TextInput';
import {Badge} from '@astryxdesign/core/Badge';
import {Divider} from '@astryxdesign/core/Divider';
import {Icon} from '@astryxdesign/core/Icon';
import {Plus, Trash2, RotateCcw, Save} from 'lucide-react';
import type {EqBand, EqPreset} from './api';
import type {Run} from './App';

export const MAX_BANDS = 5;
const FMIN = 20;
const FMAX = 20000;
const GMAX = 12;

export const FILTERS = [
  {value: '0', label: 'Peak', hasGain: true},
  {value: '1', label: 'Low shelf', hasGain: true},
  {value: '2', label: 'High shelf', hasGain: true},
  {value: '3', label: 'Low pass', hasGain: false},
  {value: '4', label: 'High pass', hasGain: false},
  {value: '5', label: 'Notch', hasGain: false},
  {value: '6', label: 'Band pass', hasGain: false},
];
const hasGain = (t: number) => FILTERS[t]?.hasGain ?? true;

/** RBJ cookbook biquad, the same formulas the headset firmware is given: [b0,b1,b2], [a1,a2]. */
function biquad(b: EqBand, fs: number): [number[], number[]] {
  const w0 = (2 * Math.PI * b.freq) / fs;
  const sn = Math.sin(w0);
  const cs = Math.cos(w0);
  const alpha = sn / (2 * Math.max(0.01, b.q));
  const A = Math.pow(10, b.gain / 40);
  const sa = Math.sqrt(A);
  let d: number;
  switch (b.type) {
    case 6:
      d = 1 + alpha;
      return [[sn / 2 / d, 0, -sn / 2 / d], [(-2 * cs) / d, (1 - alpha) / d]];
    case 4:
      d = 1 + alpha;
      return [[(1 + cs) / 2 / d, -(1 + cs) / d, (1 + cs) / 2 / d], [(-2 * cs) / d, (1 - alpha) / d]];
    case 3:
      d = 1 + alpha;
      return [[(1 - cs) / 2 / d, (1 - cs) / d, (1 - cs) / 2 / d], [(-2 * cs) / d, (1 - alpha) / d]];
    case 5:
      d = 1 + alpha;
      return [[1 / d, (-2 * cs) / d, 1 / d], [(-2 * cs) / d, (1 - alpha) / d]];
    case 1:
      d = A + 1 + (A - 1) * cs + 2 * sa * alpha;
      return [
        [(A * (A + 1 - (A - 1) * cs + 2 * sa * alpha)) / d, (2 * A * (A - 1 - (A + 1) * cs)) / d, (A * (A + 1 - (A - 1) * cs - 2 * sa * alpha)) / d],
        [(-2 * (A - 1 + (A + 1) * cs)) / d, (A + 1 + (A - 1) * cs - 2 * sa * alpha) / d],
      ];
    case 2:
      d = 1 + A - (A - 1) * cs + 2 * sa * alpha;
      return [
        [(A * (A + 1 + (A - 1) * cs + 2 * sa * alpha)) / d, (-2 * A * (A - 1 + (A + 1) * cs)) / d, (A * (A + 1 + (A - 1) * cs - 2 * sa * alpha)) / d],
        [(2 * (A - 1 - (A + 1) * cs)) / d, (1 + A - (A - 1) * cs - 2 * sa * alpha) / d],
      ];
    default:
      d = 1 + alpha / A;
      return [[(1 + alpha * A) / d, (-2 * cs) / d, (1 - alpha * A) / d], [(-2 * cs) / d, (1 - alpha / A) / d]];
  }
}

/** Magnitude in dB of one biquad at frequency f. */
function responseDb(b: EqBand, f: number, fs = 48000): number {
  const [bb, aa] = biquad(b, fs);
  const w = (2 * Math.PI * f) / fs;
  const re = (c: number[]) => c[0] + c[1] * Math.cos(w) + c[2] * Math.cos(2 * w);
  const im = (c: number[]) => -(c[1] * Math.sin(w) + c[2] * Math.sin(2 * w));
  const num = Math.hypot(re(bb), im(bb));
  const den = Math.hypot(re([1, aa[0], aa[1]]), im([1, aa[0], aa[1]]));
  return 20 * Math.log10(Math.max(1e-9, num / den));
}

/** Adjust stores an internal preset ID (a random key) where a name would go; show those as "Preset N". */
export function presetName(p: EqPreset | undefined): string | null {
  const n = p?.name?.trim();
  if (!n) return null;
  const looksLikeId = /^[A-Za-z0-9_-]{12,}$/.test(n) && /\d/.test(n) && /[A-Za-z]/.test(n);
  return looksLikeId || /^Preset \d$/.test(n) ? null : n;
}

const logPos = (f: number) => Math.log(f / FMIN) / Math.log(FMAX / FMIN);
const fromLogPos = (p: number) => FMIN * Math.pow(FMAX / FMIN, p);
const fmtHz = (f: number) => (f >= 1000 ? `${Math.round(f / 100) / 10} kHz` : `${Math.round(f)} Hz`);
const fmtDb = (g: number) => `${g > 0 ? '+' : ''}${g.toFixed(1)} dB`;

// ---------------------------------------------------------------- graph

// The graph is drawn 1:1 in pixels: as wide as its container, with a height that grows a little with it.
const PAD = {l: 40, r: 12, t: 14, b: 26};
let W = 760;
let H = 320;
let PW = W - PAD.l - PAD.r;
let PH = H - PAD.t - PAD.b;
function setSize(width: number) {
  W = Math.max(420, Math.round(width));
  H = Math.round(Math.min(440, Math.max(260, W * 0.36)));
  PW = W - PAD.l - PAD.r;
  PH = H - PAD.t - PAD.b;
}
const xOf = (f: number) => PAD.l + logPos(f) * PW;
const yOf = (g: number) => PAD.t + ((GMAX - Math.max(-GMAX - 3, Math.min(GMAX + 3, g))) / (2 * GMAX)) * PH;
const fOfX = (x: number) => fromLogPos(Math.max(0, Math.min(1, (x - PAD.l) / PW)));
const gOfY = (y: number) => GMAX - ((y - PAD.t) / PH) * 2 * GMAX;
const clampBand = (b: EqBand): EqBand => ({
  type: b.type,
  freq: Math.round(Math.max(FMIN, Math.min(FMAX, b.freq))),
  gain: Math.round(Math.max(-GMAX, Math.min(GMAX, b.gain)) * 10) / 10,
  q: Math.round(Math.max(0.1, Math.min(10, b.q)) * 100) / 100,
});

function curvePath(bands: EqBand[]) {
  const pts: string[] = [];
  for (let i = 0; i <= 200; i++) {
    const f = fromLogPos(i / 200);
    const g = bands.reduce((sum, b) => sum + responseDb(b, f), 0);
    pts.push(`${i === 0 ? 'M' : 'L'}${xOf(f).toFixed(1)},${yOf(g).toFixed(1)}`);
  }
  return pts.join(' ');
}

/** The EQ window: drag a point to move it, scroll on it for width (Q), double-click to add, Delete to remove. */
function EqGraph({bands, selected, disabled, onSelect, onChange, onCommit, onAdd, onRemove}: {
  bands: EqBand[];
  selected: number | null;
  disabled: boolean;
  onSelect: (i: number | null) => void;
  onChange: (i: number, b: EqBand) => void;
  onCommit: () => void;
  onAdd: (b: EqBand) => void;
  onRemove: (i: number) => void;
}) {
  const svg = useRef<SVGSVGElement>(null);
  const drag = useRef<{i: number; dx: number; dy: number} | null>(null);
  const [hover, setHover] = useState<number | null>(null);
  const [width, setWidth] = useState(760);
  setSize(width);
  useEffect(() => {
    const el = svg.current?.parentElement;
    if (!el) return;
    const ro = new ResizeObserver(() => setWidth(el.clientWidth || 760));
    ro.observe(el);
    setWidth(el.clientWidth || 760);
    return () => ro.disconnect();
  }, []);
  const latest = useRef({bands, selected, hover, disabled, onChange, onCommit});
  latest.current = {bands, selected, hover, disabled, onChange, onCommit};

  const total = useMemo(() => curvePath(bands), [bands, width]);
  const single = useMemo(() => (selected != null && bands[selected] ? curvePath([bands[selected]]) : null), [bands, selected, width]);

  const toView = (e: {clientX: number; clientY: number}) => {
    const r = svg.current!.getBoundingClientRect();
    return {x: ((e.clientX - r.left) / r.width) * W, y: ((e.clientY - r.top) / r.height) * H};
  };
  const handleY = (b: EqBand) => yOf(hasGain(b.type) ? b.gain : 0);

  // Scroll on a point (or anywhere, for the selected one) changes its width. Needs a non-passive listener.
  useEffect(() => {
    const el = svg.current;
    if (!el) return;
    const wheel = (e: WheelEvent) => {
      const {bands: bs, selected: sel, hover: hov, disabled: dis, onChange: change, onCommit: commit} = latest.current;
      const i = hov ?? sel;
      if (dis || i == null || !bs[i]) return;
      e.preventDefault();
      const b = bs[i];
      change(i, clampBand({...b, q: b.q * (e.deltaY < 0 ? 1.12 : 1 / 1.12)}));
      commit();
    };
    el.addEventListener('wheel', wheel, {passive: false});
    return () => el.removeEventListener('wheel', wheel);
  }, []);

  return (
    <svg
      ref={svg}
      viewBox={`0 0 ${W} ${H}`}
      width={W}
      height={H}
      role="application"
      aria-label="Equalizer. Drag a point to change its frequency and gain, scroll on it to change its width, double-click to add a band, Delete removes the selected band, arrow keys nudge it."
      tabIndex={disabled ? -1 : 0}
      style={{display: 'block', touchAction: 'none', userSelect: 'none', outline: 'none', cursor: drag.current ? 'grabbing' : 'crosshair'}}
      onPointerMove={e => {
        const d = drag.current;
        if (!d || disabled) return;
        const p = toView(e);
        const b = bands[d.i];
        onChange(d.i, clampBand({...b, freq: fOfX(p.x - d.dx), gain: hasGain(b.type) ? gOfY(p.y - d.dy) : b.gain}));
      }}
      onPointerUp={e => {
        if (drag.current) {
          svg.current?.releasePointerCapture(e.pointerId);
          drag.current = null;
          onCommit();
        }
      }}
      onPointerDown={e => {
        if (e.target === svg.current || (e.target as Element).getAttribute('data-bg')) onSelect(null);
      }}
      onDoubleClick={e => {
        if (disabled || bands.length >= MAX_BANDS || (e.target as Element).getAttribute('data-handle')) return;
        const p = toView(e);
        onAdd(clampBand({type: 0, freq: fOfX(p.x), gain: gOfY(p.y), q: 1}));
      }}
      onKeyDown={e => {
        if (disabled || selected == null || !bands[selected]) return;
        const b = bands[selected];
        const step = e.shiftKey ? 5 : 1;
        let next: EqBand | null = null;
        if (e.key === 'Delete' || e.key === 'Backspace') {
          e.preventDefault();
          onRemove(selected);
          return;
        }
        if (e.key === 'ArrowLeft') next = {...b, freq: fromLogPos(logPos(b.freq) - 0.005 * step)};
        if (e.key === 'ArrowRight') next = {...b, freq: fromLogPos(logPos(b.freq) + 0.005 * step)};
        if (e.key === 'ArrowUp' && hasGain(b.type)) next = {...b, gain: b.gain + 0.5 * step};
        if (e.key === 'ArrowDown' && hasGain(b.type)) next = {...b, gain: b.gain - 0.5 * step};
        if (next) {
          e.preventDefault();
          onChange(selected, clampBand(next));
          onCommit();
        }
      }}>
      <rect data-bg="1" x={PAD.l} y={PAD.t} width={PW} height={PH} fill="var(--color-accent)" fillOpacity={0.03} rx={6} />
      {[-12, -9, -6, -3, 0, 3, 6, 9, 12].map(g => (
        <g key={g} pointerEvents="none">
          <line x1={PAD.l} x2={W - PAD.r} y1={yOf(g)} y2={yOf(g)} stroke="var(--color-border)" strokeWidth={g === 0 ? 1.4 : 0.6} strokeOpacity={g % 6 === 0 ? 1 : 0.5} />
          {g % 6 === 0 && (
            <text x={PAD.l - 8} y={yOf(g) + 3.5} fontSize={11} textAnchor="end" fill="var(--color-text-secondary, currentColor)">
              {g > 0 ? `+${g}` : g}
            </text>
          )}
        </g>
      ))}
      {[20, 50, 100, 200, 500, 1000, 2000, 5000, 10000, 20000].map(f => (
        <g key={f} pointerEvents="none">
          <line x1={xOf(f)} x2={xOf(f)} y1={PAD.t} y2={H - PAD.b} stroke="var(--color-border)" strokeWidth={0.6} strokeOpacity={0.6} />
          <text x={Math.min(W - PAD.r - 10, xOf(f))} y={H - 8} fontSize={11} textAnchor="middle" fill="var(--color-text-secondary, currentColor)">
            {f >= 1000 ? `${f / 1000}k` : f}
          </text>
        </g>
      ))}
      {single && <path d={single} fill="none" stroke="var(--color-accent)" strokeOpacity={0.45} strokeWidth={1.5} strokeDasharray="5 4" pointerEvents="none" />}
      <path d={`${total} L${W - PAD.r},${yOf(0)} L${PAD.l},${yOf(0)} Z`} fill="var(--color-accent)" fillOpacity={0.12} pointerEvents="none" />
      <path d={total} fill="none" stroke="var(--color-accent)" strokeWidth={3} strokeLinejoin="round" pointerEvents="none" />
      {bands.map((b, i) => {
        const on = i === selected;
        return (
          <g
            key={i}
            style={{cursor: disabled ? 'default' : 'grab'}}
            onPointerEnter={() => setHover(i)}
            onPointerLeave={() => setHover(h => (h === i ? null : h))}
            onPointerDown={e => {
              if (disabled) return;
              e.stopPropagation();
              onSelect(i);
              svg.current?.focus();
              const p = toView(e);
              drag.current = {i, dx: p.x - xOf(b.freq), dy: p.y - handleY(b)};
              svg.current?.setPointerCapture(e.pointerId);
            }}>
            <title>{`Band ${i + 1}: ${FILTERS[b.type]?.label ?? 'Peak'}, ${fmtHz(b.freq)}${hasGain(b.type) ? `, ${fmtDb(b.gain)}` : ''}, Q ${b.q.toFixed(2)}`}</title>
            <circle data-handle="1" cx={xOf(b.freq)} cy={handleY(b)} r={on ? 14 : 12} fill="var(--color-accent)" stroke={on ? 'var(--color-text, #fff)' : 'none'} strokeWidth={2.5} />
            <text data-handle="1" x={xOf(b.freq)} y={handleY(b) + 4} fontSize={12} fontWeight={700} textAnchor="middle" fill="var(--color-background, #000)" pointerEvents="none">
              {i + 1}
            </text>
          </g>
        );
      })}
      {bands.length === 0 && (
        <text x={PAD.l + PW / 2} y={PAD.t + PH / 2 - 14} fontSize={13} textAnchor="middle" fill="var(--color-text-secondary, currentColor)" pointerEvents="none">
          Flat. Double-click to add a band.
        </text>
      )}
    </svg>
  );
}

// ---------------------------------------------------------------- editor

function same(a: EqBand[], b: EqBand[]) {
  return JSON.stringify(a) === JSON.stringify(b);
}

export function EqEditor({slot, preset, disabled, deviceKey, run}: {slot: number; preset: EqPreset | undefined; disabled: boolean; deviceKey: string; run: Run}) {
  const stored = preset?.bands ?? [];
  const storedName = presetName(preset) ?? `Preset ${slot}`;
  const [bands, setBands] = useState<EqBand[]>(stored);
  const [name, setName] = useState(storedName);
  const [selected, setSelected] = useState<number | null>(null);
  const [saving, setSaving] = useState(false);
  const timer = useRef<number | undefined>(undefined);
  const latest = useRef(bands);
  latest.current = bands;
  const dirty = !same(bands, stored) || name !== storedName;

  // Follow the headset when nothing is being edited; start over when another preset is picked.
  useEffect(() => {
    if (!dirty) {
      setBands(stored);
      setName(storedName);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [JSON.stringify(preset)]);
  useEffect(() => {
    setBands(stored);
    setName(storedName);
    setSelected(null);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [slot]);

  const send = (next: EqBand[], save: boolean, nm = name) =>
    run('headset', {device: deviceKey, setting: 'eqBands', value: {slot, name: nm, bands: next, save}}, !save);
  // Live preview: at most every 120 ms while dragging, and once more when the drag ends.
  const lastSent = useRef(0);
  const schedule = (delay: number) => {
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => {
      lastSent.current = Date.now();
      send(latest.current, false);
    }, delay);
  };
  const setBand = (i: number, b: EqBand) => {
    setBands(bs => bs.map((x, j) => (j === i ? b : x)));
    schedule(Math.max(0, 120 - (Date.now() - lastSent.current)));
  };
  const commit = () => schedule(30);
  const replace = (next: EqBand[]) => {
    setBands(next);
    latest.current = next;
    schedule(30);
  };

  const save = async () => {
    window.clearTimeout(timer.current);
    setSaving(true);
    await send(bands, true);
    setSaving(false);
  };
  const discard = () => {
    window.clearTimeout(timer.current);
    setBands(stored);
    setName(storedName);
    setSelected(null);
    send(stored, false, storedName);
  };
  const add = (b: EqBand) => {
    if (bands.length >= MAX_BANDS) return;
    replace([...bands, b]);
    setSelected(bands.length);
  };
  const addInGap = () => {
    const used = bands.map(b => b.freq).sort((a, b) => a - b);
    let f = 1000;
    if (used.length) {
      const pts = [FMIN, ...used, FMAX].map(logPos);
      let best = 0;
      for (let i = 0; i < pts.length - 1; i++) if (pts[i + 1] - pts[i] > pts[best + 1] - pts[best]) best = i;
      f = Math.round(fromLogPos((pts[best] + pts[best + 1]) / 2));
    }
    add({type: 0, freq: f, gain: 0, q: 1});
  };
  const remove = (i: number) => {
    replace(bands.filter((_, j) => j !== i));
    setSelected(null);
  };

  useEffect(() => () => window.clearTimeout(timer.current), []);

  if (!preset) {
    return (
      <Text type="supporting" color="secondary">
        The EQ curves are read when the headset is on.
      </Text>
    );
  }

  const sel = selected != null ? bands[selected] : undefined;
  const editSel = (patch: Partial<EqBand>) => {
    if (selected == null || !sel) return;
    const next = bands.map((b, j) => (j === selected ? clampBand({...b, ...patch}) : b));
    replace(next);
  };

  return (
    <VStack gap={4}>
      <EqGraph bands={bands} selected={selected} disabled={disabled} onSelect={setSelected} onChange={setBand} onCommit={commit} onAdd={add} onRemove={remove} />
      <Text type="supporting" color="secondary" justify="center">
        Each numbered point is one EQ band (up to 5) · drag it to change frequency and gain · scroll on it to make it wider or narrower · double-click to add a band · Delete removes it
      </Text>

      {sel && selected != null ? (
        <HStack gap={3} vAlign="end" wrap="wrap">
          <VStack gap={1}>
            <Text type="label" color="secondary">
              Band {selected + 1}
            </Text>
            <Selector label="Filter type" isLabelHidden options={FILTERS.map(f => ({value: f.value, label: f.label}))} value={String(sel.type)} width={150} isDisabled={disabled} onChange={v => v != null && editSel({type: Number(v)})} />
          </VStack>
          <VStack gap={0} width={120}>
            <NumberInput label="Frequency (Hz)" size="sm" min={FMIN} max={FMAX} step={1} value={sel.freq} isDisabled={disabled} onChange={v => editSel({freq: v})} />
          </VStack>
          <VStack gap={0} width={110}>
            <NumberInput label="Gain (dB)" size="sm" min={-GMAX} max={GMAX} step={0.5} value={sel.gain} isDisabled={disabled || !hasGain(sel.type)} onChange={v => editSel({gain: v})} />
          </VStack>
          <VStack gap={0} width={100}>
            <NumberInput label="Width (Q)" size="sm" min={0.1} max={10} step={0.05} value={sel.q} isDisabled={disabled} onChange={v => editSel({q: v})} />
          </VStack>
          <StackItem size="fill">
            <HStack hAlign="end">
              <Button label="Remove band" variant="ghost" size="sm" icon={<Icon icon={Trash2} size="sm" />} isDisabled={disabled} onClick={() => remove(selected)} />
            </HStack>
          </StackItem>
        </HStack>
      ) : (
        <HStack gap={3} vAlign="center" wrap="wrap">
          <Button label="Add band" variant="secondary" size="sm" icon={<Icon icon={Plus} size="sm" />} isDisabled={disabled || bands.length >= MAX_BANDS} onClick={addInGap} />
          <Text type="supporting" color="secondary">
            {bands.length}/{MAX_BANDS} bands · click a point to fine-tune it
          </Text>
        </HStack>
      )}

      <Divider />
      <HStack gap={3} vAlign="center" wrap="wrap">
        <TextInput label="Preset name" isLabelHidden value={name} width={200} isDisabled={disabled} onChange={v => setName(v.replace(/[^\x20-\x7e]/g, '').slice(0, 24))} />
        {dirty && <Badge label="Previewing, not saved" variant="orange" />}
        <StackItem size="fill">
          <HStack gap={2} hAlign="end">
            <Button label="Discard" variant="ghost" icon={<Icon icon={RotateCcw} size="sm" />} isDisabled={disabled || !dirty} onClick={discard} />
            <Button label={`Save to preset ${slot}`} variant="primary" icon={<Icon icon={Save} size="sm" />} isDisabled={disabled || !dirty || saving} onClick={save} />
          </HStack>
        </StackItem>
      </HStack>
    </VStack>
  );
}
