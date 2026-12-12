// Parametric EQ editor for the Fractal Scape: up to five bands per preset, previewed live on the
// headset while you edit, stored when you press Save.
import {useEffect, useMemo, useRef, useState} from 'react';
import {VStack, HStack, StackItem} from '@astryxdesign/core/Layout';
import {Text} from '@astryxdesign/core/Text';
import {Slider} from '@astryxdesign/core/Slider';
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

const logPos = (f: number) => Math.log(f / FMIN) / Math.log(FMAX / FMIN);
const fromLogPos = (p: number) => FMIN * Math.pow(FMAX / FMIN, p);
const fmtHz = (f: number) => (f >= 1000 ? `${Math.round(f / 100) / 10} kHz` : `${Math.round(f)} Hz`);
const fmtDb = (g: number) => `${g > 0 ? '+' : ''}${g.toFixed(1)} dB`;

// ---------------------------------------------------------------- curve

function EqCurve({bands}: {bands: EqBand[]}) {
  const W = 640;
  const H = 200;
  const pad = {l: 36, r: 8, t: 8, b: 22};
  const x = (f: number) => pad.l + logPos(f) * (W - pad.l - pad.r);
  const y = (g: number) => pad.t + ((GMAX - Math.max(-GMAX - 3, Math.min(GMAX + 3, g))) / (2 * GMAX)) * (H - pad.t - pad.b);
  const path = useMemo(() => {
    const pts: string[] = [];
    for (let i = 0; i <= 160; i++) {
      const f = fromLogPos(i / 160);
      const g = bands.reduce((sum, b) => sum + responseDb(b, f), 0);
      pts.push(`${i === 0 ? 'M' : 'L'}${x(f).toFixed(1)},${y(g).toFixed(1)}`);
    }
    return pts.join(' ');
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [bands]);
  const grid = 'var(--color-border)';
  const label = 'var(--color-text-secondary, currentColor)';
  return (
    <svg viewBox={`0 0 ${W} ${H}`} width="100%" role="img" aria-label="Frequency response of this preset" style={{display: 'block'}}>
      {[-12, -6, 0, 6, 12].map(g => (
        <g key={g}>
          <line x1={pad.l} x2={W - pad.r} y1={y(g)} y2={y(g)} stroke={grid} strokeWidth={g === 0 ? 1.2 : 0.6} strokeDasharray={g === 0 ? undefined : '3 4'} />
          <text x={pad.l - 6} y={y(g) + 3} fontSize={10} textAnchor="end" fill={label}>
            {g > 0 ? `+${g}` : g}
          </text>
        </g>
      ))}
      {[50, 100, 200, 500, 1000, 2000, 5000, 10000].map(f => (
        <g key={f}>
          <line x1={x(f)} x2={x(f)} y1={pad.t} y2={H - pad.b} stroke={grid} strokeWidth={0.6} strokeDasharray="3 4" />
          <text x={x(f)} y={H - 6} fontSize={10} textAnchor="middle" fill={label}>
            {f >= 1000 ? `${f / 1000}k` : f}
          </text>
        </g>
      ))}
      <path d={path} fill="none" stroke="var(--color-accent)" strokeWidth={2.5} strokeLinejoin="round" />
      {bands.map((b, i) => (
        <g key={i}>
          <circle cx={x(b.freq)} cy={y(hasGain(b.type) ? b.gain : 0)} r={9} fill="var(--color-accent)" />
          <text x={x(b.freq)} y={y(hasGain(b.type) ? b.gain : 0) + 3.5} fontSize={10} fontWeight={700} textAnchor="middle" fill="var(--color-background, #000)">
            {i + 1}
          </text>
        </g>
      ))}
    </svg>
  );
}

// ---------------------------------------------------------------- editor

function same(a: EqBand[], b: EqBand[]) {
  return JSON.stringify(a) === JSON.stringify(b);
}

export function EqEditor({slot, preset, disabled, deviceKey, run}: {slot: number; preset: EqPreset | undefined; disabled: boolean; deviceKey: string; run: Run}) {
  const stored = preset?.bands ?? [];
  const [bands, setBands] = useState<EqBand[]>(stored);
  const [name, setName] = useState(preset?.name ?? `Preset ${slot}`);
  const [saving, setSaving] = useState(false);
  const timer = useRef<number | undefined>(undefined);
  const dirty = !same(bands, stored) || name !== (preset?.name ?? `Preset ${slot}`);

  // Follow the headset when nothing is being edited (another preset picked, saved elsewhere, ...).
  useEffect(() => {
    if (!dirty) {
      setBands(stored);
      setName(preset?.name ?? `Preset ${slot}`);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [slot, JSON.stringify(preset)]);
  useEffect(() => {
    setBands(stored);
    setName(preset?.name ?? `Preset ${slot}`);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [slot]);

  const send = (next: EqBand[], save: boolean, nm = name) =>
    run('headset', {device: deviceKey, setting: 'eqBands', value: {slot, name: nm, bands: next, save}}, !save);

  const preview = (next: EqBand[]) => {
    setBands(next);
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => send(next, false), 180);
  };
  const update = (i: number, patch: Partial<EqBand>) => preview(bands.map((b, j) => (j === i ? {...b, ...patch} : b)));

  const save = async () => {
    window.clearTimeout(timer.current);
    setSaving(true);
    await send(bands, true);
    setSaving(false);
  };
  const discard = () => {
    window.clearTimeout(timer.current);
    setBands(stored);
    setName(preset?.name ?? `Preset ${slot}`);
    send(stored, false, preset?.name ?? `Preset ${slot}`);
  };
  const addBand = () => {
    // Put the new band where there's room: halfway (on a log scale) between neighbours, or at 1 kHz.
    const used = bands.map(b => b.freq).sort((a, b) => a - b);
    let f = 1000;
    if (used.length) {
      const pts = [FMIN, ...used, FMAX].map(logPos);
      let best = 0;
      for (let i = 0; i < pts.length - 1; i++) if (pts[i + 1] - pts[i] > pts[best + 1] - pts[best]) best = i;
      f = Math.round(fromLogPos((pts[best] + pts[best + 1]) / 2));
    }
    preview([...bands, {type: 0, freq: f, gain: 0, q: 1}]);
  };

  if (!preset) {
    return (
      <Text type="supporting" color="secondary">
        The EQ curves are read when the headset is on.
      </Text>
    );
  }

  return (
    <VStack gap={5}>
      <EqCurve bands={bands} />
      {bands.length === 0 && (
        <Text color="secondary" justify="center">
          Flat: no bands. Add one to shape the sound.
        </Text>
      )}
      {bands.map((b, i) => (
        <VStack key={i} gap={3}>
          {i > 0 && <Divider />}
          <HStack gap={3} vAlign="center">
            <Badge label={String(i + 1)} variant="green" />
            <Selector
              label={`Band ${i + 1} type`}
              isLabelHidden
              options={FILTERS.map(f => ({value: f.value, label: f.label}))}
              value={String(b.type)}
              width={150}
              isDisabled={disabled}
              onChange={v => v != null && update(i, {type: Number(v)})}
            />
            <StackItem size="fill">
              <Text color="secondary" hasTabularNumbers>
                {fmtHz(b.freq)}
                {hasGain(b.type) ? ` · ${fmtDb(b.gain)}` : ''} · Q {b.q.toFixed(2)}
              </Text>
            </StackItem>
            <Button label={`Remove band ${i + 1}`} isIconOnly variant="ghost" size="sm" icon={<Icon icon={Trash2} size="sm" />} isDisabled={disabled} onClick={() => preview(bands.filter((_, j) => j !== i))} />
          </HStack>
          <BandSlider label="Frequency" shown={fmtHz(b.freq)} min={0} max={1000} value={Math.round(logPos(b.freq) * 1000)} format={v => fmtHz(fromLogPos(v / 1000))} disabled={disabled} onChange={v => update(i, {freq: Math.round(fromLogPos(v / 1000))})} />
          {hasGain(b.type) && <BandSlider label="Gain" shown={fmtDb(b.gain)} min={-GMAX * 2} max={GMAX * 2} value={Math.round(b.gain * 2)} format={v => fmtDb(v / 2)} disabled={disabled} onChange={v => update(i, {gain: v / 2})} />}
          <BandSlider
            label="Width (Q)"
            shown={b.q.toFixed(2)}
            min={0}
            max={100}
            value={Math.round((Math.log(b.q / 0.1) / Math.log(100)) * 100)}
            format={v => (0.1 * Math.pow(100, v / 100)).toFixed(2)}
            disabled={disabled}
            onChange={v => update(i, {q: Math.round(0.1 * Math.pow(100, v / 100) * 100) / 100})}
          />
        </VStack>
      ))}
      <HStack gap={3} vAlign="center" wrap="wrap">
        <Button label="Add band" variant="secondary" icon={<Icon icon={Plus} size="sm" />} isDisabled={disabled || bands.length >= MAX_BANDS} onClick={addBand} />
        <StackItem size="fill">
          <Text type="supporting" color="secondary">
            {bands.length}/{MAX_BANDS} bands{dirty ? ' · previewing on the headset, not saved yet' : ''}
          </Text>
        </StackItem>
      </HStack>
      <Divider />
      <HStack gap={3} vAlign="center" wrap="wrap">
        <TextInput label="Preset name" isLabelHidden value={name} width={200} isDisabled={disabled} onChange={v => setName(v.replace(/[^\x20-\x7e]/g, '').slice(0, 24))} />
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

function BandSlider({label, shown, min, max, value, format, disabled, onChange}: {label: string; shown: string; min: number; max: number; value: number; format: (v: number) => string; disabled: boolean; onChange: (v: number) => void}) {
  return (
    <HStack gap={4} vAlign="center">
      <VStack gap={0} width={110}>
        <Text type="supporting" weight="medium">
          {label}
        </Text>
      </VStack>
      <StackItem size="fill">
        <Slider label={label} isLabelHidden min={min} max={max} step={1} value={value} formatValue={format} isDisabled={disabled} onChange={(v: number) => onChange(v)} />
      </StackItem>
      <VStack gap={0} width={80}>
        <Text type="supporting" weight="semibold" hasTabularNumbers justify="end">
          {shown}
        </Text>
      </VStack>
    </HStack>
  );
}
