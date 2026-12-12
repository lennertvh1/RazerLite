// Keychron / VIA keyboards: keymap per layer, knobs, macros and Keychron's own settings.
import { useEffect, useMemo, useState } from "react";
import { VStack, HStack, StackItem } from "@astryxdesign/core/Layout";
import { Text } from "@astryxdesign/core/Text";
import { Button } from "@astryxdesign/core/Button";
import { Selector } from "@astryxdesign/core/Selector";
import {
  SegmentedControl,
  SegmentedControlItem,
} from "@astryxdesign/core/SegmentedControl";
import { TabList, Tab } from "@astryxdesign/core/TabList";
import { TextInput } from "@astryxdesign/core/TextInput";
import { NumberInput } from "@astryxdesign/core/NumberInput";
import { CheckboxInput } from "@astryxdesign/core/CheckboxInput";
import { Switch } from "@astryxdesign/core/Switch";
import { Slider } from "@astryxdesign/core/Slider";
import { Badge } from "@astryxdesign/core/Badge";
import { Banner } from "@astryxdesign/core/Banner";
import { Divider } from "@astryxdesign/core/Divider";
import { Icon } from "@astryxdesign/core/Icon";
import {
  RefreshCw,
  RotateCcw,
  RotateCw,
  Plus,
  Trash2,
  Save,
  ArrowUp,
  ArrowDown,
  Type,
  Keyboard as KeyboardIcon,
  Timer,
} from "lucide-react";
import type { Device, ViaKeyboard } from "./api";
import { PageHeader, PageGrid, Section, type Run } from "./App";
import {
  basicKeys,
  capLabel,
  catalogue,
  keyLabel,
  keyTitle,
  modsLabel,
  parseMacro,
  serializeMacro,
  type MacroAction,
} from "./keycodes";

const U = 56; // pixels per key unit in the drawing

type Target =
  | { kind: "key"; row: number; col: number }
  | { kind: "enc"; id: number; dir: 0 | 1 };

/** Keychron's usual four layers: the Mac/Windows switch picks 0 or 2, Fn adds 1 or 3. */
function layerName(kb: ViaKeyboard, name: string, l: number) {
  if (kb.layers === 4 && name.startsWith("Keychron"))
    return ["Mac", "Mac Fn", "Windows", "Windows Fn"][l];
  return `Layer ${l}`;
}

// ---------------------------------------------------------------- keyboard drawing

function KeyboardView({
  kb,
  layer,
  target,
  onPick,
}: {
  kb: ViaKeyboard;
  layer: number;
  target: Target | null;
  onPick: (t: Target) => void;
}) {
  const keys = kb.keys;
  const maxX = Math.max(1, ...keys.map((k) => k[0] + k[2]));
  const maxY = Math.max(1, ...keys.map((k) => k[1] + k[3]));
  const code = (row: number, col: number) =>
    kb.keymap[(layer * kb.rows + row) * kb.cols + col] ?? 0;
  return (
    <svg
      viewBox={`-4 -4 ${maxX * U + 8} ${maxY * U + 8}`}
      width="100%"
      role="group"
      aria-label="Keyboard layout"
      style={{ display: "block", userSelect: "none" }}
    >
      {keys.map((k, i) => {
        const [x, y, w, h, row, col, enc, r = 0, rx = 0, ry = 0] = k;
        const c = code(row, col);
        const label = capLabel(c, kb.custom);
        const on =
          target?.kind === "key" && target.row === row && target.col === col;
        const transform = r ? `rotate(${r} ${rx * U} ${ry * U})` : undefined;
        const small = label.length > 6;
        return (
          <g
            key={i}
            transform={transform}
            style={{ cursor: "pointer" }}
            onClick={() => onPick({ kind: "key", row, col })}
          >
            <title>{`${keyTitle(c, kb.custom)}  (row ${row}, column ${col})`}</title>
            <rect
              x={x * U + 2}
              y={y * U + 2}
              width={w * U - 4}
              height={h * U - 4}
              rx={enc >= 0 ? (Math.min(w, h) * U) / 2 - 2 : 7}
              fill={
                on
                  ? "var(--color-accent)"
                  : c === 1
                    ? "transparent"
                    : "var(--color-background-secondary, rgba(255,255,255,0.06))"
              }
              stroke={on ? "var(--color-accent)" : "var(--color-border)"}
              strokeWidth={1.2}
              strokeDasharray={c === 1 ? "4 3" : undefined}
            />
            <text
              x={x * U + (w * U) / 2}
              y={y * U + (h * U) / 2 + (small ? 3.5 : 4.5)}
              fontSize={small ? 9.5 : 12.5}
              fontWeight={600}
              textAnchor="middle"
              fill={
                on
                  ? "var(--color-background, #000)"
                  : c === 1
                    ? "var(--color-text-secondary, currentColor)"
                    : "var(--color-text, currentColor)"
              }
              pointerEvents="none"
            >
              {label.length > 11 ? label.slice(0, 10) + "…" : label}
            </text>
          </g>
        );
      })}
    </svg>
  );
}

// ---------------------------------------------------------------- keycode picker

function Picker({
  kb,
  current,
  onAssign,
}: {
  kb: ViaKeyboard;
  current: number;
  onAssign: (code: number) => void;
}) {
  const cats = useMemo(
    () => catalogue(kb.layers, kb.macros.length, kb.custom),
    [kb.layers, kb.macros.length, kb.custom],
  );
  const [cat, setCat] = useState("basic");
  const [query, setQuery] = useState("");
  const items = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return cats.find((c) => c.id === cat)?.items ?? [];
    const seen = new Set<number>();
    return cats
      .flatMap((c) => c.items)
      .filter(
        (i) =>
          (i.label + " " + (i.title ?? "")).toLowerCase().includes(q) &&
          !seen.has(i.code) &&
          seen.add(i.code),
      );
  }, [cats, cat, query]);

  return (
    <VStack gap={3}>
      <HStack gap={3} vAlign="center" wrap="wrap">
        <StackItem size="fill">
          <TabList
            value={query ? "" : cat}
            onChange={(v) => (setCat(v), setQuery(""))}
            size="sm"
          >
            {[
              ...cats.map((c) => (
                <Tab key={c.id} value={c.id} label={c.label} />
              )),
              <Tab key="combo" value="combo" label="Combos" />,
            ]}
          </TabList>
        </StackItem>
        <TextInput
          label="Search keycodes"
          isLabelHidden
          placeholder="Search…"
          value={query}
          width={180}
          onChange={setQuery}
        />
      </HStack>
      {cat === "combo" && !query ? (
        <ComboBuilder kb={kb} current={current} onAssign={onAssign} />
      ) : (
        <HStack gap={2} wrap="wrap">
          {items.map((i) => (
            <Button
              key={i.code}
              label={i.label || "None"}
              size="sm"
              variant={i.code === current ? "primary" : "secondary"}
              onClick={() => onAssign(i.code)}
            />
          ))}
          {items.length === 0 && (
            <Text color="secondary">No keycodes match.</Text>
          )}
        </HStack>
      )}
    </VStack>
  );
}

/** Modifier + key, hold-for-modifier / tap-for-key, hold-for-layer / tap-for-key, or a raw keycode. */
function ComboBuilder({
  kb,
  current,
  onAssign,
}: {
  kb: ViaKeyboard;
  current: number;
  onAssign: (code: number) => void;
}) {
  const basics = useMemo(() => basicKeys(), []);
  const [kind, setKind] = useState<"mods" | "mt" | "lt" | "hex">("mods");
  const [mods, setMods] = useState(0x01);
  const [right, setRight] = useState(false);
  const [base, setBase] = useState(0x06); // C
  const [layer, setLayer] = useState(1);
  const [hex, setHex] = useState(current.toString(16).padStart(4, "0"));
  const m = (mods & 0x0f) | (right ? 0x10 : 0);
  const code =
    kind === "mods"
      ? (m << 8) | base
      : kind === "mt"
        ? 0x2000 | (m << 8) | base
        : kind === "lt"
          ? 0x4000 | ((layer & 0x0f) << 8) | base
          : parseInt(hex, 16) || 0;
  return (
    <VStack gap={4}>
      <SegmentedControl
        label="Kind of key"
        value={kind}
        onChange={(v) => setKind(v as typeof kind)}
      >
        <SegmentedControlItem value="mods" label="Modifier + key" />
        <SegmentedControlItem value="mt" label="Hold modifier, tap key" />
        <SegmentedControlItem value="lt" label="Hold layer, tap key" />
        <SegmentedControlItem value="hex" label="Raw keycode" />
      </SegmentedControl>
      {kind !== "hex" && (
        <HStack gap={4} vAlign="end" wrap="wrap">
          {kind !== "lt" ? (
            <HStack gap={3} vAlign="center" wrap="wrap">
              {[0x01, 0x02, 0x04, 0x08].map((b) => (
                <CheckboxInput
                  key={b}
                  label={modsLabel(b)}
                  value={(mods & b) !== 0}
                  onChange={(on) => setMods(on ? mods | b : mods & ~b)}
                />
              ))}
              <CheckboxInput
                label="Right-hand"
                value={right}
                onChange={setRight}
              />
            </HStack>
          ) : (
            <Selector
              label="Layer"
              options={Array.from({ length: kb.layers }, (_, l) => ({
                value: String(l),
                label: `Layer ${l}`,
              }))}
              value={String(layer)}
              width={140}
              onChange={(v) => v != null && setLayer(Number(v))}
            />
          )}
          <Selector
            label="Key"
            options={basics.map((b) => ({
              value: String(b.code),
              label: b.label,
            }))}
            value={String(base)}
            width={180}
            onChange={(v) => v != null && setBase(Number(v))}
          />
        </HStack>
      )}
      {kind === "hex" && (
        <TextInput
          label="Keycode (hex)"
          value={hex}
          width={160}
          startIcon={<Text color="secondary">0x</Text>}
          onChange={(v) => setHex(v.replace(/[^0-9a-fA-F]/g, "").slice(0, 4))}
        />
      )}
      <HStack gap={3} vAlign="center">
        <Text>
          Result:{" "}
          <Text weight="semibold">{keyLabel(code, kb.custom) || "None"}</Text>
        </Text>
        <Button
          label="Assign"
          variant="primary"
          size="sm"
          isDisabled={kind !== "hex" && kind !== "lt" && (mods & 0x0f) === 0}
          onClick={() => onAssign(code)}
        />
      </HStack>
    </VStack>
  );
}

// ---------------------------------------------------------------- keymap page

export function KeymapPage({ device, run }: { device: Device; run: Run }) {
  const kb = device.via!.keyboard!;
  const [layer, setLayer] = useState(0);
  const [target, setTarget] = useState<Target | null>(null);
  const dev: Run = (path, body = {}, quiet = false) =>
    run(path, { ...body, device: device.key }, quiet);
  const encoders = kb.encoders[layer] ?? [];
  const current = !target
    ? 0
    : target.kind === "key"
      ? (kb.keymap[(layer * kb.rows + target.row) * kb.cols + target.col] ?? 0)
      : (encoders[target.id]?.[target.dir] ?? 0);

  // Order of keys on screen, to move on to the next key after assigning (like VIA does).
  const order = useMemo(
    () =>
      [...kb.keys]
        .sort((a, b) => a[1] - b[1] || a[0] - b[0])
        .map((k) => ({ row: k[4], col: k[5] })),
    [kb.keys],
  );

  const assign = async (code: number) => {
    if (!target) return;
    if (target.kind === "key") {
      await dev(
        "via-key",
        { layer, row: target.row, col: target.col, code },
        true,
      );
      const i = order.findIndex(
        (k) => k.row === target.row && k.col === target.col,
      );
      if (i >= 0 && i + 1 < order.length)
        setTarget({ kind: "key", ...order[i + 1] });
    } else
      await dev(
        "via-encoder",
        { layer, id: target.id, dir: target.dir, code },
        true,
      );
  };

  if (kb.keys.length === 0 || kb.layers === 0) {
    return (
      <VStack gap={6}>
        <PageHeader
          device={device}
          title="Keys"
          description="Remap any key, on every layer."
        />
        <Banner
          status="warning"
          title="Keymap not available"
          description="This keyboard didn't share its keymap. Connect it with the USB cable and press Read again."
        />
        <HStack>
          <Button
            label="Read again"
            icon={<Icon icon={RefreshCw} size="sm" />}
            onClick={() => dev("via-reload")}
          />
        </HStack>
      </VStack>
    );
  }

  return (
    <VStack gap={6}>
      <PageHeader
        device={device}
        title="Keys"
        description="Click a key, then pick what it should do. Changes are stored in the keyboard right away and work on every computer."
      />
      <Section
        title="Layout"
        description={
          kb.layers === 4 && device.name.startsWith("Keychron")
            ? "Keychron keyboards use the Mac or Windows layer depending on the switch on the keyboard; Fn layers are active while Fn is held."
            : "Transparent keys (dashed) do what the layer below does."
        }
        end={
          <Button
            label="Reload from keyboard"
            isIconOnly
            size="sm"
            variant="ghost"
            icon={<Icon icon={RefreshCw} size="sm" />}
            onClick={() => dev("via-reload")}
          />
        }
      >
        <VStack gap={4}>
          <SegmentedControl
            label="Layer"
            value={String(layer)}
            onChange={(v) => setLayer(Number(v))}
          >
            {Array.from({ length: kb.layers }, (_, l) => (
              <SegmentedControlItem
                key={l}
                value={String(l)}
                label={layerName(kb, device.name, l)}
              />
            ))}
          </SegmentedControl>
          <KeyboardView
            kb={kb}
            layer={layer}
            target={target}
            onPick={setTarget}
          />
          {encoders.length > 0 && (
            <HStack gap={3} vAlign="center" wrap="wrap">
              <Text weight="medium">Knob</Text>
              {encoders.map((e, id) =>
                ([0, 1] as const).map((dir) => (
                  <Button
                    key={`${id}-${dir}`}
                    size="sm"
                    variant={
                      target?.kind === "enc" &&
                      target.id === id &&
                      target.dir === dir
                        ? "primary"
                        : "secondary"
                    }
                    icon={<Icon icon={dir ? RotateCw : RotateCcw} size="sm" />}
                    label={`${encoders.length > 1 ? `Knob ${id + 1} ` : ""}${dir ? "right" : "left"}: ${keyLabel(e[dir], kb.custom) || "None"}`}
                    onClick={() => setTarget({ kind: "enc", id, dir })}
                  />
                )),
              )}
            </HStack>
          )}
        </VStack>
      </Section>
      <Section
        title={
          target
            ? target.kind === "key"
              ? `Key: ${keyTitle(current, kb.custom)}`
              : `Knob turned ${target.dir ? "right" : "left"}: ${keyTitle(current, kb.custom)}`
            : "Pick a key above"
        }
        description={
          target
            ? "Choose the new action. The next key is selected afterwards, so you can go through a row quickly."
            : undefined
        }
      >
        {target ? (
          <Picker kb={kb} current={current} onAssign={assign} />
        ) : (
          <Text color="secondary">
            Click any key on the drawing to change it.
          </Text>
        )}
      </Section>
    </VStack>
  );
}

// ---------------------------------------------------------------- macros page

const ACTION_ICON = {
  text: Type,
  tap: KeyboardIcon,
  down: ArrowDown,
  up: ArrowUp,
  delay: Timer,
};
const ACTION_KIND = [
  { value: "text", label: "Type text" },
  { value: "tap", label: "Tap key" },
  { value: "down", label: "Hold key down" },
  { value: "up", label: "Release key" },
  { value: "delay", label: "Wait" },
];

export function MacrosPage({ device, run }: { device: Device; run: Run }) {
  const kb = device.via!.keyboard!;
  const stored = useMemo(() => kb.macros.map(parseMacro), [kb.macros]);
  const [macros, setMacros] = useState<MacroAction[][]>(stored);
  const [sel, setSel] = useState(0);
  const basics = useMemo(() => basicKeys(), []);
  const dirty = JSON.stringify(macros) !== JSON.stringify(stored);
  useEffect(() => {
    if (!dirty) setMacros(stored);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [stored]);
  const used = macros.reduce((n, m) => n + serializeMacro(m).length + 1, 0);
  const actions = macros[sel] ?? [];
  const setActions = (a: MacroAction[]) =>
    setMacros((ms) => ms.map((m, i) => (i === sel ? a : m)));
  const edit = (i: number, a: MacroAction) =>
    setActions(actions.map((x, j) => (j === i ? a : x)));
  const move = (i: number, d: number) => {
    const j = i + d;
    if (j < 0 || j >= actions.length) return;
    const next = [...actions];
    [next[i], next[j]] = [next[j], next[i]];
    setActions(next);
  };
  const summary = (m: MacroAction[]) =>
    m.length === 0
      ? "Empty"
      : m
          .map((a) =>
            a.kind === "text"
              ? `“${a.text}”`
              : a.kind === "delay"
                ? `${a.ms} ms`
                : `${a.kind === "tap" ? "" : a.kind === "down" ? "↓" : "↑"}${keyLabel(a.code)}`,
          )
          .join(" ")
          .slice(0, 60);

  if (kb.macros.length === 0) {
    return (
      <VStack gap={6}>
        <PageHeader
          device={device}
          title="Macros"
          description="Sequences of keys and text that one key can send."
        />
        <Banner
          status="info"
          title="No macros on this keyboard"
          description="Its firmware has no room for macros."
        />
      </VStack>
    );
  }

  return (
    <VStack gap={6}>
      <PageHeader
        device={device}
        title="Macros"
        description="A macro types text and presses keys for you. Put one on a key under Keys → Macros. Macros are stored in the keyboard."
      />
      <HStack gap={2} wrap="wrap">
        {macros.map((m, i) => (
          <Button
            key={i}
            size="sm"
            label={`Macro ${i}`}
            variant={i === sel ? "primary" : m.length ? "secondary" : "ghost"}
            onClick={() => setSel(i)}
          />
        ))}
      </HStack>
      <VStack gap={0}>
        <Section
          title={`Macro ${sel}`}
          description={`${summary(actions)}. Runs from top to bottom; a key held down stays down until a Release step.`}
          end={
            <Badge
              label={`${used} / ${kb.macroSize} bytes`}
              variant={used > kb.macroSize ? "warning" : "green"}
            />
          }
        >
          <VStack gap={3}>
            {actions.length === 0 && (
              <Text color="secondary">
                This macro is empty. Add a step below.
              </Text>
            )}
            {actions.map((a, i) => (
              <HStack key={i} gap={3} vAlign="center" wrap="wrap">
                <Icon icon={ACTION_ICON[a.kind]} color="secondary" />
                <Selector
                  label={`Step ${i + 1}`}
                  isLabelHidden
                  options={ACTION_KIND}
                  value={a.kind}
                  width={160}
                  onChange={(v) => {
                    if (!v || v === a.kind) return;
                    if (v === "text") edit(i, { kind: "text", text: "" });
                    else if (v === "delay") edit(i, { kind: "delay", ms: 100 });
                    else
                      edit(i, {
                        kind: v as "tap" | "down" | "up",
                        code: "code" in a ? a.code : 0x04,
                      });
                  }}
                />
                <StackItem size="fill">
                  {a.kind === "text" ? (
                    <TextInput
                      label="Text"
                      isLabelHidden
                      value={a.text}
                      placeholder="Text to type (English letters and symbols)"
                      onChange={(v) =>
                        edit(i, {
                          kind: "text",
                          text: v.replace(/[^\x20-\x7e]/g, ""),
                        })
                      }
                    />
                  ) : a.kind === "delay" ? (
                    <VStack gap={0} width={140}>
                      <NumberInput
                        label="Milliseconds"
                        isLabelHidden
                        min={0}
                        max={9999}
                        step={50}
                        value={a.ms}
                        onChange={(v) => edit(i, { kind: "delay", ms: v })}
                      />
                    </VStack>
                  ) : (
                    <Selector
                      label="Key"
                      isLabelHidden
                      options={basics.map((b) => ({
                        value: String(b.code),
                        label: b.label,
                      }))}
                      value={String(a.code)}
                      width={200}
                      onChange={(v) =>
                        v != null && edit(i, { ...a, code: Number(v) })
                      }
                    />
                  )}
                </StackItem>
                <Button
                  label="Move up"
                  isIconOnly
                  size="sm"
                  variant="ghost"
                  icon={<Icon icon={ArrowUp} size="sm" />}
                  isDisabled={i === 0}
                  onClick={() => move(i, -1)}
                />
                <Button
                  label="Move down"
                  isIconOnly
                  size="sm"
                  variant="ghost"
                  icon={<Icon icon={ArrowDown} size="sm" />}
                  isDisabled={i === actions.length - 1}
                  onClick={() => move(i, 1)}
                />
                <Button
                  label="Remove step"
                  isIconOnly
                  size="sm"
                  variant="ghost"
                  icon={<Icon icon={Trash2} size="sm" />}
                  onClick={() => setActions(actions.filter((_, j) => j !== i))}
                />
              </HStack>
            ))}
            <HStack gap={2} wrap="wrap">
              <Button
                label="Text"
                size="sm"
                variant="secondary"
                icon={<Icon icon={Plus} size="sm" />}
                onClick={() =>
                  setActions([...actions, { kind: "text", text: "" }])
                }
              />
              <Button
                label="Key"
                size="sm"
                variant="secondary"
                icon={<Icon icon={Plus} size="sm" />}
                onClick={() =>
                  setActions([...actions, { kind: "tap", code: 0x04 }])
                }
              />
              <Button
                label="Key combo"
                size="sm"
                variant="secondary"
                icon={<Icon icon={Plus} size="sm" />}
                onClick={() =>
                  setActions([
                    ...actions,
                    { kind: "down", code: 0xe0 },
                    { kind: "tap", code: 0x06 },
                    { kind: "up", code: 0xe0 },
                  ])
                }
              />
              <Button
                label="Wait"
                size="sm"
                variant="secondary"
                icon={<Icon icon={Plus} size="sm" />}
                onClick={() =>
                  setActions([...actions, { kind: "delay", ms: 100 }])
                }
              />
            </HStack>
            <Divider />
            <HStack gap={2} hAlign="end">
              <Button
                label="Discard"
                variant="ghost"
                icon={<Icon icon={RotateCcw} size="sm" />}
                isDisabled={!dirty}
                onClick={() => setMacros(stored)}
              />
              <Button
                label="Save macros"
                variant="primary"
                icon={<Icon icon={Save} size="sm" />}
                isDisabled={!dirty || used > kb.macroSize}
                onClick={() =>
                  run("via-macros", {
                    device: device.key,
                    macros: macros.map(serializeMacro),
                  })
                }
              />
            </HStack>
          </VStack>
        </Section>
      </VStack>
    </VStack>
  );
}

// ---------------------------------------------------------------- Keychron settings page

const DEBOUNCE_TYPES = [
  { value: "0", label: "Symmetric, global (default)" },
  { value: "1", label: "Symmetric, per row" },
  { value: "2", label: "Symmetric, per key" },
  { value: "3", label: "Eager, per row" },
  { value: "4", label: "Eager, per key" },
  { value: "5", label: "Eager press, deferred release" },
  { value: "6", label: "Off" },
];

export const hasKeychronSettings = (kb?: ViaKeyboard) =>
  !!kb && Object.values(kb.keychron).some((v) => v != null);

export function KeyboardSettingsPage({
  device,
  run,
}: {
  device: Device;
  run: Run;
}) {
  const kc = device.via!.keyboard!.keychron;
  const set = (setting: string, value: object) =>
    run("via-keychron", { device: device.key, setting, value });
  const [deb, setDeb] = useState(kc.debounce?.time ?? 5);
  const [lpm, setLpm] = useState(kc.lpm ?? { backlight: 300, idle: 1800 });
  const rates = kc.rate
    ? [0, 1, 2, 3, 4, 5, 6].filter((d) => kc.rate!.mask & (1 << d))
    : [];
  return (
    <VStack gap={6}>
      <PageHeader
        device={device}
        title="Settings"
        description="Keychron's own keyboard settings. They're stored in the keyboard."
      />
      <PageGrid>
        {kc.rate && (
          <Section
            title="Report rate"
            description="How often the keyboard reports to the computer over the cable. Higher is snappier; 1000 Hz is plenty for most use."
          >
            <SegmentedControl
              label="Report rate"
              value={String(kc.rate.div)}
              onChange={(v) => set("rate", { div: Number(v) })}
            >
              {rates.map((d) => (
                <SegmentedControlItem
                  key={d}
                  value={String(d)}
                  label={`${8000 >> d >= 1000 ? `${(8000 >> d) / 1000}K` : 8000 >> d} Hz`}
                />
              ))}
            </SegmentedControl>
          </Section>
        )}
        {kc.debounce && (
          <Section
            title="Debounce"
            description="How long a key has to settle before a press counts. Lower is faster; raise it if a key sometimes types twice."
          >
            <VStack gap={4}>
              <Selector
                label="Method"
                options={DEBOUNCE_TYPES}
                value={String(kc.debounce.type)}
                width={300}
                onChange={(v) =>
                  v != null && set("debounce", { type: Number(v), time: deb })
                }
              />
              <HStack gap={4} vAlign="center">
                <StackItem size="fill">
                  <Slider
                    label="Debounce time"
                    isLabelHidden
                    min={0}
                    max={50}
                    step={1}
                    value={deb}
                    onChange={(v: number) => setDeb(v)}
                    onChangeEnd={(v: number) =>
                      set("debounce", { type: kc.debounce!.type, time: v })
                    }
                    formatValue={(v: number) => `${v} ms`}
                  />
                </StackItem>
                <Text weight="semibold" hasTabularNumbers>
                  {deb} ms
                </Text>
              </HStack>
            </VStack>
          </Section>
        )}
        {kc.nkro != null && (
          <Section title="N-key rollover">
            <Switch
              label="N-key rollover"
              description="Every key you press at the same time is registered. Turn it off if an old BIOS or KVM switch doesn't like the keyboard."
              value={kc.nkro}
              onChange={(on: boolean) => set("nkro", { on })}
            />
          </Section>
        )}
        {kc.lpm && (
          <Section
            title="Wireless sleep"
            description="Saves battery when the keyboard is wireless."
          >
            <VStack gap={4}>
              <HStack gap={4} vAlign="end" wrap="wrap">
                <VStack gap={0} width={200}>
                  <NumberInput
                    label="Backlight off after (seconds)"
                    min={5}
                    max={65535}
                    value={lpm.backlight}
                    onChange={(v) => setLpm({ ...lpm, backlight: v })}
                  />
                </VStack>
                <VStack gap={0} width={200}>
                  <NumberInput
                    label="Sleep after (seconds)"
                    min={60}
                    max={65535}
                    value={lpm.idle}
                    onChange={(v) => setLpm({ ...lpm, idle: v })}
                  />
                </VStack>
                <Button
                  label="Save"
                  variant="primary"
                  isDisabled={
                    lpm.backlight === kc.lpm.backlight &&
                    lpm.idle === kc.lpm.idle
                  }
                  onClick={() => set("lpm", lpm)}
                />
              </HStack>
            </VStack>
          </Section>
        )}
      </PageGrid>
    </VStack>
  );
}
