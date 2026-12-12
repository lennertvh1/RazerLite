// Pages for non-Razer devices: Keychron (VIA) keyboards and the Fractal Design Scape headset.
import { useEffect, useRef, useState } from "react";
import { VStack, HStack, StackItem } from "@astryxdesign/core/Layout";
import { Text } from "@astryxdesign/core/Text";
import { Slider } from "@astryxdesign/core/Slider";
import { Selector } from "@astryxdesign/core/Selector";
import { Switch } from "@astryxdesign/core/Switch";
import {
  SegmentedControl,
  SegmentedControlItem,
} from "@astryxdesign/core/SegmentedControl";
import { Badge } from "@astryxdesign/core/Badge";
import { Banner } from "@astryxdesign/core/Banner";
import { Icon } from "@astryxdesign/core/Icon";
import { Mic, MicOff } from "lucide-react";
import type { Device, ViaControl } from "./api";
import { PageHeader, PageGrid, Wide, Section, ColorRow, type Run } from "./App";
import { EqEditor } from "./eq";

// ---------------------------------------------------------------- VIA helpers

/** VIA dropdown options are [label, value] pairs or bare labels (value = index). */
function dropdownOptions(c: ViaControl): { value: string; label: string }[] {
  const raw = Array.isArray(c.options) ? c.options : [];
  return raw.map((o, i) => {
    const [label, value] = Array.isArray(o)
      ? [String(o[0]), Number(o[1])]
      : [String(o), i];
    return { value: String(value), label: cleanLabel(label) };
  });
}

/** "07. RAINBOW_MOVING_CHEVRON" -> "Rainbow moving chevron" */
function cleanLabel(s: string): string {
  const t = s
    .replace(/^\s*\d+\.\s*/, "")
    .replace(/_/g, " ")
    .trim();
  if (t !== t.toUpperCase()) return t;
  const lower = t.toLowerCase();
  return lower.charAt(0).toUpperCase() + lower.slice(1);
}

function rangeOf(c: ViaControl): [number, number] {
  const o = Array.isArray(c.options) ? c.options : [];
  return [Number(o[0] ?? 0), Number(o[1] ?? 255)];
}

/** Evaluates VIA's showIf expressions, e.g. "{id_qmk_rgb_matrix_effect} != 0 && {x} > 1". */
export function evalShowIf(
  expr: string | null,
  values: Record<string, number>,
): boolean {
  if (!expr) return true;
  const tokens = expr.match(/\{[^}]+\}|\d+|==|!=|>=|<=|&&|\|\||[<>()!]/g) ?? [];
  let i = 0;
  const peek = () => tokens[i];
  const next = () => tokens[i++];
  const primary = (): number => {
    const t = next();
    if (t === "(") {
      const v = or();
      next(); // ')'
      return v;
    }
    if (t === "!") return primary() ? 0 : 1;
    if (t && t.startsWith("{")) return values[t.slice(1, -1)] ?? 0;
    return Number(t ?? 0);
  };
  const cmp = (): number => {
    let a = primary();
    while (["==", "!=", ">", "<", ">=", "<="].includes(peek())) {
      const op = next();
      const b = primary();
      a = Number(
        op === "=="
          ? a === b
          : op === "!="
            ? a !== b
            : op === ">"
              ? a > b
              : op === "<"
                ? a < b
                : op === ">="
                  ? a >= b
                  : a <= b,
      );
    }
    return a;
  };
  const and = (): number => {
    let a = cmp();
    while (peek() === "&&") {
      next();
      const b = cmp();
      a = Number(Boolean(a) && Boolean(b));
    }
    return a;
  };
  const or = (): number => {
    let a = and();
    while (peek() === "||") {
      next();
      const b = and();
      a = Number(Boolean(a) || Boolean(b));
    }
    return a;
  };
  try {
    return Boolean(or());
  } catch {
    return true;
  }
}

// QMK colours are hue/saturation (0-255) at the brightness the brightness slider sets.
function hsToHex(h: number, s: number): string {
  const hh = (h / 255) * 6;
  const sat = s / 255;
  const c = sat;
  const x = c * (1 - Math.abs((hh % 2) - 1));
  const [r, g, b] =
    hh < 1
      ? [c, x, 0]
      : hh < 2
        ? [x, c, 0]
        : hh < 3
          ? [0, c, x]
          : hh < 4
            ? [0, x, c]
            : hh < 5
              ? [x, 0, c]
              : [c, 0, x];
  const m = 1 - c;
  return [r, g, b]
    .map((v) =>
      Math.round((v + m) * 255)
        .toString(16)
        .padStart(2, "0"),
    )
    .join("")
    .toUpperCase();
}
function hexToHs(hex: string): [number, number] {
  const n = parseInt(hex, 16);
  const [r, g, b] = [(n >> 16) & 255, (n >> 8) & 255, n & 255].map(
    (v) => v / 255,
  );
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const d = max - min;
  let h = 0;
  if (d > 0)
    h =
      max === r
        ? ((g - b) / d + 6) % 6
        : max === g
          ? (b - r) / d + 2
          : (r - g) / d + 4;
  const s = max === 0 ? 0 : d / max;
  return [Math.round((h / 6) * 255) % 256, Math.round(s * 255)];
}

// ---------------------------------------------------------------- Keychron lighting

export function ViaLightingPage({ device, run }: { device: Device; run: Run }) {
  const controls = device.via?.controls ?? [];
  const [values, setValues] = useState<
    Record<string, number | [number, number]>
  >(() => Object.fromEntries(controls.map((c) => [c.name, c.value])));
  const timer = useRef<number | undefined>(undefined);
  const disabled = !device.responsive;

  const send = (
    name: string,
    value: number | [number, number],
    save: boolean,
    delay = 0,
  ) => {
    setValues((v) => ({ ...v, [name]: value }));
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(
      () => run("via", { device: device.key, name, value, save }, true),
      delay,
    );
  };

  const numeric: Record<string, number> = Object.fromEntries(
    Object.entries(values).map(([k, v]) => [k, Array.isArray(v) ? v[0] : v]),
  );
  const groups = [...new Set(controls.map((c) => c.group || "Lighting"))];

  return (
    <VStack gap={6}>
      <PageHeader
        device={device}
        title="Lighting"
        description="Changes go straight to the keyboard and are stored in it, so they also work without RazerLite running."
      />
      {device.via && device.via.protocol > 0 && device.via.protocol < 9 && (
        <Banner
          status="warning"
          title="Old VIA firmware"
          description="This keyboard reports an older VIA protocol. If lighting doesn't respond, update its firmware from Keychron's website."
        />
      )}
      <PageGrid>
        {groups.map((g) => (
          <Section key={g} title={g.split("/").pop()?.trim() || "Lighting"}>
            <VStack gap={5}>
              {controls
                .filter(
                  (c) =>
                    (c.group || "Lighting") === g &&
                    evalShowIf(c.showIf, numeric),
                )
                .map((c) => (
                  <ViaControlRow
                    key={c.name}
                    control={c}
                    value={values[c.name] ?? c.value}
                    disabled={disabled}
                    send={send}
                  />
                ))}
            </VStack>
          </Section>
        ))}
      </PageGrid>
    </VStack>
  );
}

function ViaControlRow({
  control: c,
  value,
  disabled,
  send,
}: {
  control: ViaControl;
  value: number | [number, number];
  disabled: boolean;
  send: (
    name: string,
    value: number | [number, number],
    save: boolean,
    delay?: number,
  ) => void;
}) {
  const label =
    c.label ?? cleanLabel(c.name.replace(/^id_qmk_rgb_matrix_/, ""));
  if (c.type === "dropdown") {
    return (
      <HStack gap={4} vAlign="center">
        <VStack gap={0} width={120}>
          <Text weight="medium">{label}</Text>
        </VStack>
        <Selector
          label={label}
          isLabelHidden
          options={dropdownOptions(c)}
          value={String(value)}
          width={260}
          isDisabled={disabled}
          onChange={(v) => v != null && send(c.name, Number(v), true)}
        />
      </HStack>
    );
  }
  if (c.type === "color") {
    const [h, s] = Array.isArray(value) ? value : [0, 255];
    return (
      <ColorRow
        label={label}
        value={hsToHex(h, s)}
        disabled={disabled}
        onChange={(hex, delay) => send(c.name, hexToHs(hex), true, delay)}
      />
    );
  }
  if (c.type === "toggle") {
    return (
      <Switch
        label={label}
        value={Boolean(value)}
        isDisabled={disabled}
        onChange={(on: boolean) => send(c.name, on ? 1 : 0, true)}
      />
    );
  }
  if (c.type === "range") {
    const [min, max] = rangeOf(c);
    const n = typeof value === "number" ? value : 0;
    const pct = (v: number) =>
      `${Math.round(((v - min) / Math.max(1, max - min)) * 100)}%`;
    return (
      <HStack gap={4} vAlign="center">
        <VStack gap={0} width={120}>
          <Text weight="medium">{label}</Text>
        </VStack>
        <StackItem size="fill">
          <Slider
            label={label}
            isLabelHidden
            min={min}
            max={max}
            step={1}
            value={n}
            isDisabled={disabled}
            formatValue={pct}
            onChange={(v: number) => send(c.name, v, false, 120)}
            onChangeEnd={(v: number) => send(c.name, v, true)}
          />
        </StackItem>
        <VStack gap={0} width={48}>
          <Text weight="semibold" hasTabularNumbers justify="end">
            {pct(n)}
          </Text>
        </VStack>
      </HStack>
    );
  }
  return null;
}

// ---------------------------------------------------------------- Fractal Scape

export function HeadsetAudioPage({
  device,
  run,
}: {
  device: Device;
  run: Run;
}) {
  const h = device.headset!;
  const [sidetone, setSidetone] = useState(h.sidetone);
  useEffect(() => setSidetone(h.sidetone), [h.sidetone]);
  const set = (setting: string, value: number | boolean) =>
    run("headset", { device: device.key, setting, value });
  const disabled = !device.responsive || !h.connected;

  return (
    <VStack gap={6}>
      <PageHeader
        device={device}
        title="Audio"
        description="Settings are stored in the headset, so they also work without this app running. Lighting effects stay in Fractal's Adjust app."
      />
      {!h.connected && (
        <Banner
          status="info"
          title="Headset not connected"
          description="The dongle is plugged in, but the headset is off or out of range. Turn it on to change settings."
        />
      )}

      <PageGrid>
        <Wide>
          <Section
            title="Equalizer"
            description="Picks the preset the headset uses (the lights on the headset show the same number). Edit its curve below: you hear changes right away, and Save stores them in the headset."
          >
            <VStack gap={5}>
              <SegmentedControl
                label="EQ preset"
                value={String(h.eqSlot)}
                isDisabled={disabled}
                onChange={(v) => set("eq", Number(v))}
              >
                {[1, 2, 3].map((n) => (
                  <SegmentedControlItem
                    key={n}
                    value={String(n)}
                    label={
                      h.eq?.[n - 1]
                        ? `${n} · ${h.eq[n - 1].name}`
                        : `Preset ${n}`
                    }
                  />
                ))}
              </SegmentedControl>
              <EqEditor
                slot={h.eqSlot >= 1 && h.eqSlot <= 3 ? h.eqSlot : 1}
                preset={
                  h.eq?.[(h.eqSlot >= 1 && h.eqSlot <= 3 ? h.eqSlot : 1) - 1]
                }
                disabled={disabled}
                deviceKey={device.key}
                run={run}
              />
            </VStack>
          </Section>
        </Wide>
        <Section
          title="Microphone"
          end={
            h.connected ? (
              h.micMuted ? (
                <Badge
                  label="Muted"
                  variant="warning"
                  icon={<Icon icon={MicOff} size="sm" />}
                />
              ) : (
                <Badge
                  label={h.boomMic ? "Boom mic" : "Built-in mic"}
                  variant="green"
                  icon={<Icon icon={Mic} size="sm" />}
                />
              )
            ) : undefined
          }
        >
          <VStack gap={5}>
            <Switch
              label="Noise cancelling"
              description="Filters keyboard clicks and background noise from your voice."
              value={h.noiseCancelling}
              isDisabled={disabled}
              onChange={(on: boolean) => set("noiseCancelling", on)}
            />
            <HStack gap={4} vAlign="center">
              <VStack gap={0} width={120}>
                <Text weight="medium">Sidetone</Text>
                <Text type="supporting" color="secondary">
                  Hear your own voice
                </Text>
              </VStack>
              <StackItem size="fill">
                <Slider
                  label="Sidetone"
                  isLabelHidden
                  min={0}
                  max={100}
                  step={10}
                  value={sidetone}
                  isDisabled={disabled}
                  formatValue={(v: number) => (v === 0 ? "Off" : `${v}%`)}
                  onChange={(v: number) => setSidetone(v)}
                  onChangeEnd={(v: number) => set("sidetone", v)}
                />
              </StackItem>
              <VStack gap={0} width={48}>
                <Text weight="semibold" hasTabularNumbers justify="end">
                  {sidetone === 0 ? "Off" : `${sidetone}%`}
                </Text>
              </VStack>
            </HStack>
          </VStack>
        </Section>

        <Section
          title="Lighting"
          description="Turns the headset's lighting on or off. Effects and colours are set in Adjust."
        >
          <Switch
            label="Lighting"
            value={h.lightOn}
            isDisabled={disabled}
            onChange={(on: boolean) => set("light", on)}
          />
        </Section>
      </PageGrid>
    </VStack>
  );
}
