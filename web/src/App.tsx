import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import {
  Layout,
  LayoutContent,
  LayoutPanel,
  VStack,
  HStack,
  StackItem,
} from "@astryxdesign/core/Layout";
import { Text, Heading } from "@astryxdesign/core/Text";
import { Card } from "@astryxdesign/core/Card";
import { Grid, GridSpan } from "@astryxdesign/core/Grid";
import { ClickableCard } from "@astryxdesign/core/ClickableCard";
import { Button } from "@astryxdesign/core/Button";
import { Slider } from "@astryxdesign/core/Slider";
import { NumberInput } from "@astryxdesign/core/NumberInput";
import { Selector } from "@astryxdesign/core/Selector";
import { Switch } from "@astryxdesign/core/Switch";
import { TextInput } from "@astryxdesign/core/TextInput";
import {
  SegmentedControl,
  SegmentedControlItem,
} from "@astryxdesign/core/SegmentedControl";
import { List, ListItem } from "@astryxdesign/core/List";
import { Badge } from "@astryxdesign/core/Badge";
import { Banner } from "@astryxdesign/core/Banner";
import { AlertDialog } from "@astryxdesign/core/AlertDialog";
import { ProgressBar } from "@astryxdesign/core/ProgressBar";
import { StatusDot } from "@astryxdesign/core/StatusDot";
import { Divider } from "@astryxdesign/core/Divider";
import { Icon } from "@astryxdesign/core/Icon";
import { Kbd } from "@astryxdesign/core/Kbd";
import { Center } from "@astryxdesign/core/Center";
import { useToast } from "@astryxdesign/core/Toast";
import {
  Gauge,
  MousePointerClick,
  BatteryMedium,
  BatteryCharging,
  Settings2,
  Mouse,
  Keyboard,
  RefreshCw,
  ChevronsLeft,
  ChevronsRight,
  CircleDot,
  Circle,
  Crosshair,
  Sparkles,
  Headphones,
  RectangleHorizontal,
  Box,
  Download,
  ArrowLeft,
  ArrowRight,
  ListVideo,
  SlidersHorizontal,
  AudioLines,
} from "lucide-react";
import {
  getState,
  post,
  type AppState,
  type ButtonId,
  type Device,
  type Zone,
} from "./api";
import { ViaLightingPage, HeadsetAudioPage } from "./others";
import {
  KeymapPage,
  MacrosPage,
  KeyboardSettingsPage,
  hasKeychronSettings,
} from "./keymap";
import { MixerPage } from "./mixer";
import { comboFromEvent, prettyCombo } from "./keys";

type Page =
  | "performance"
  | "keys"
  | "macros"
  | "kbsettings"
  | "lighting"
  | "audio"
  | "buttons"
  | "power"
  | "settings"
  | "mixer";
export type Run = (
  path: string,
  body?: object,
  quiet?: boolean,
) => Promise<boolean>;

const MIN_DPI = 100;
const fmt = (n: number) => n.toLocaleString("en-US");
const round50 = (n: number, max = 30000) =>
  Math.min(max, Math.max(MIN_DPI, Math.round(n / 50) * 50));

// The DPI slider is logarithmic so 400–3200 gets as much room as 6400–30000.
const SLIDER_STEPS = 1000;
const dpiToPos = (dpi: number, max: number) =>
  Math.round(
    (SLIDER_STEPS * Math.log(dpi / MIN_DPI)) / Math.log(max / MIN_DPI),
  );
const posToDpi = (pos: number, max: number) =>
  round50(MIN_DPI * Math.pow(max / MIN_DPI, pos / SLIDER_STEPS), max);
const dpiMarks = (max: number) =>
  [400, 800, 1600, 3200, 6400, 12800, max].map((d) => ({
    value: dpiToPos(d, max),
    label: d >= 1000 ? `${Math.round(d / 100) / 10}K` : String(d),
  }));

const iconTile = {
  borderRadius: "var(--radius-container)",
  backgroundColor: "var(--color-accent-muted)",
  flexShrink: 0,
} as const;

const TYPE_ICON = {
  mouse: Mouse,
  keyboard: Keyboard,
  mousemat: RectangleHorizontal,
  headset: Headphones,
  accessory: Box,
};

const shortName = (d: Device) =>
  d.name.replace(/^Razer /, "").replace(/^Fractal Design /, "Fractal ");

function pagesFor(d: Device | undefined): Page[] {
  const pages: Page[] = [];
  if (d && (d.caps.dpi || d.caps.stages || d.caps.polling))
    pages.push("performance");
  if (d?.via?.keyboard) pages.push("keys");
  if (d && (d.zones.length > 0 || (d.via?.controls.length ?? 0) > 0))
    pages.push("lighting");
  if (d?.via?.keyboard && d.via.keyboard.macros.length > 0)
    pages.push("macros");
  if (hasKeychronSettings(d?.via?.keyboard)) pages.push("kbsettings");
  if (d && d.headset) pages.push("audio");
  if (d && d.type === "mouse" && !d.brand) pages.push("buttons");
  if (d && (d.caps.battery || d.caps.idle)) pages.push("power");
  return pages;
}

function readStored(key: string): string | null {
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}
function writeStored(key: string, value: string) {
  try {
    window.localStorage.setItem(key, value);
  } catch {
    /* storage can be unavailable; selection just won't be remembered */
  }
}

// ---------------------------------------------------------------- shell

export default function App() {
  const showToast = useToast();
  const [state, setState] = useState<AppState | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [selected, setSelected] = useState<string | null>(
    readStored("razerlite.device"),
  );
  const [page, setPage] = useState<Page>("performance");

  const refresh = useCallback(async () => {
    try {
      setState(await getState());
      setLoadError(null);
    } catch (e) {
      setLoadError(e instanceof Error ? e.message : "Can't reach RazerLite.");
    }
  }, []);

  useEffect(() => {
    refresh();
    const t = window.setInterval(refresh, 2500);
    return () => window.clearInterval(t);
  }, [refresh]);

  const run = useCallback<Run>(
    async (path, body = {}, quiet = false) => {
      const r = await post(path, body);
      if (r.state) setState(r.state);
      if (!quiet || !r.ok)
        showToast({
          body: r.message,
          type: r.ok ? "info" : "error",
          uniqueID: path,
        });
      return r.ok;
    },
    [showToast],
  );

  const devices = state?.devices ?? [];
  const device = devices.find((d) => d.key === selected) ?? devices[0];
  const devicePages = pagesFor(device);
  const effectivePage: Page =
    page === "settings" || page === "mixer" || devicePages.includes(page)
      ? page
      : (devicePages[0] ?? "settings");

  const selectDevice = (key: string) => {
    setSelected(key);
    writeStored("razerlite.device", key);
  };

  const pageNav: { id: Page; label: string; icon: typeof Gauge }[] = [
    { id: "performance", label: "Performance", icon: Gauge },
    { id: "keys", label: "Keys", icon: Keyboard },
    { id: "lighting", label: "Lighting", icon: Sparkles },
    { id: "macros", label: "Macros", icon: ListVideo },
    { id: "kbsettings", label: "Keyboard settings", icon: SlidersHorizontal },
    { id: "audio", label: "Audio", icon: Headphones },
    { id: "buttons", label: "Buttons", icon: MousePointerClick },
    { id: "power", label: "Power", icon: BatteryMedium },
  ];

  const sidebar = (
    <VStack gap={5} padding={4} height="100%">
      <HStack gap={3} vAlign="center" paddingInline={2} paddingBlockStart={2}>
        <Center width={36} height={36} style={iconTile}>
          <Icon icon={Mouse} color="accent" />
        </Center>
        <VStack gap={0}>
          <Heading level={3} accessibilityLevel={1}>
            RazerLite
          </Heading>
          <Text type="supporting" color="secondary">
            Razer, Keychron & Fractal
          </Text>
        </VStack>
      </HStack>

      <VStack gap={1}>
        <Text
          type="label"
          color="secondary"
          style={{ paddingInline: "var(--spacing-3)" }}
        >
          Devices
        </Text>
        {devices.length === 0 ? (
          <Text
            type="supporting"
            color="secondary"
            style={{ paddingInline: "var(--spacing-3)" }}
          >
            {state ? "None connected" : "Looking…"}
          </Text>
        ) : (
          <VStack gap={2}>
            {devices.map((d) => (
              <DeviceCard
                key={d.key}
                device={d}
                isSelected={
                  d.key === device?.key && effectivePage !== "settings"
                }
                onSelect={() => {
                  selectDevice(d.key);
                  if (
                    effectivePage === "settings" ||
                    !pagesFor(d).includes(effectivePage)
                  )
                    setPage(pagesFor(d)[0] ?? "settings");
                }}
              />
            ))}
          </VStack>
        )}
      </VStack>

      {device && devicePages.length > 0 && (
        <VStack gap={1}>
          <Text
            type="label"
            color="secondary"
            style={{ paddingInline: "var(--spacing-3)" }}
          >
            {shortName(device)}
          </Text>
          <List density="balanced">
            {pageNav
              .filter((p) => devicePages.includes(p.id))
              .map((p) => (
                <ListItem
                  key={p.id}
                  label={p.label}
                  startContent={<Icon icon={p.icon} />}
                  isSelected={effectivePage === p.id}
                  aria-current={effectivePage === p.id ? "page" : undefined}
                  onClick={() => setPage(p.id)}
                />
              ))}
          </List>
        </VStack>
      )}

      <VStack gap={1}>
        <Text
          type="label"
          color="secondary"
          style={{ paddingInline: "var(--spacing-3)" }}
        >
          RazerLite
        </Text>
        <List density="balanced">
          {state?.audio && (
            <ListItem
              label="Audio mixer"
              startContent={<Icon icon={AudioLines} />}
              endContent={
                state.audio.enabled ? (
                  <Badge label="On" variant="green" />
                ) : undefined
              }
              isSelected={effectivePage === "mixer"}
              onClick={() => setPage("mixer")}
            />
          )}
          <ListItem
            label="Settings"
            startContent={<Icon icon={Settings2} />}
            endContent={
              state?.update?.available ? (
                <Badge label="Update" variant="green" />
              ) : undefined
            }
            isSelected={effectivePage === "settings"}
            onClick={() => setPage("settings")}
          />
        </List>
      </VStack>

      <StackItem size="fill">
        <VStack gap={1} vAlign="end" paddingInline={2} paddingBlockStart={4}>
          {state?.demo && <Badge label="Demo mode" variant="warning" />}
          {state?.update?.isDevBuild && (
            <Badge label="Development build" variant="orange" />
          )}
          <Text type="supporting" color="secondary">
            v{state?.version ?? "…"} · not affiliated with Razer, Keychron or
            Fractal
          </Text>
        </VStack>
      </StackItem>
    </VStack>
  );

  return (
    <Layout
      height="fill"
      style={{ height: "100dvh" }}
      start={
        <LayoutPanel hasDivider padding={0} width={280} label="Navigation">
          {sidebar}
        </LayoutPanel>
      }
      content={
        <LayoutContent role="main" padding={8}>
          <VStack gap={6} maxWidth={1680}>
            <UpdateBanner state={state} run={run} />
            <StatusBanner
              state={state}
              device={device}
              loadError={loadError}
              onRetry={() => run("reconnect")}
            />
            {state && device && effectivePage === "performance" && (
              <PerformancePage key={device.key} device={device} run={run} />
            )}
            {state && device && effectivePage === "lighting" && !device.via && (
              <LightingPage key={device.key} device={device} run={run} />
            )}
            {state && device && effectivePage === "lighting" && device.via && (
              <ViaLightingPage key={device.key} device={device} run={run} />
            )}
            {state && device && effectivePage === "audio" && (
              <HeadsetAudioPage key={device.key} device={device} run={run} />
            )}
            {state && device && effectivePage === "keys" && (
              <KeymapPage key={device.key} device={device} run={run} />
            )}
            {state && device && effectivePage === "macros" && (
              <MacrosPage key={device.key} device={device} run={run} />
            )}
            {state && device && effectivePage === "kbsettings" && (
              <KeyboardSettingsPage
                key={device.key}
                device={device}
                run={run}
              />
            )}
            {state && device && effectivePage === "power" && (
              <PowerPage key={device.key} device={device} run={run} />
            )}
            {state && device && effectivePage === "buttons" && (
              <ButtonsPage state={state} device={device} run={run} />
            )}
            {state?.audio && effectivePage === "mixer" && (
              <MixerPage state={state} run={run} />
            )}
            {state && effectivePage === "settings" && (
              <SettingsPage state={state} run={run} />
            )}
          </VStack>
        </LayoutContent>
      }
    />
  );
}

function DeviceCard({
  device: d,
  isSelected,
  onSelect,
}: {
  device: Device;
  isSelected: boolean;
  onSelect: () => void;
}) {
  const ok = d.responsive;
  const lowBattery = ok && d.battery >= 0 && d.battery <= 15 && !d.charging;
  return (
    <ClickableCard
      label={d.name}
      onClick={onSelect}
      variant={isSelected ? "green" : "muted"}
      padding={4}
    >
      <VStack gap={3}>
        <HStack gap={2} vAlign="center">
          <StatusDot
            variant={ok ? "success" : "warning"}
            label={ok ? "Connected" : "Not responding"}
            isPulsing={!ok}
          />
          <StackItem size="fill">
            <Text weight="semibold" maxLines={1}>
              {shortName(d)}
            </Text>
          </StackItem>
          <Icon
            icon={TYPE_ICON[d.type] ?? Box}
            size="sm"
            color={isSelected ? "accent" : "secondary"}
          />
        </HStack>
        <HStack gap={2} vAlign="center" hAlign="between">
          <Text type="supporting" color="secondary">
            {ok ? d.connection : "Not responding"}
          </Text>
          {d.audioLinked && (
            <Badge
              label="Mixer"
              variant="green"
              icon={<Icon icon={AudioLines} size="sm" />}
            />
          )}
        </HStack>
        {ok && d.battery >= 0 && (
          <VStack gap={2}>
            <HStack hAlign="between" vAlign="center">
              <HStack gap={1} vAlign="center">
                <Icon
                  icon={d.charging ? BatteryCharging : BatteryMedium}
                  size="sm"
                  color={
                    d.charging ? "accent" : lowBattery ? "warning" : "secondary"
                  }
                />
                <Text
                  type="supporting"
                  color={d.charging ? "accent" : "secondary"}
                >
                  {d.charging ? "Charging" : "Battery"}
                </Text>
              </HStack>
              <Text type="supporting" weight="semibold" hasTabularNumbers>
                {d.battery}%
              </Text>
            </HStack>
            <ProgressBar
              label="Battery level"
              isLabelHidden
              value={d.battery}
              variant={lowBattery ? "warning" : "accent"}
            />
          </VStack>
        )}
      </VStack>
    </ClickableCard>
  );
}

/** Sections side by side when the window is wide, stacked when it's narrow. */
export function PageGrid({ children }: { children: ReactNode }) {
  return (
    <Grid columns={{ minWidth: 520, repeat: "fit" }} gap={6} align="start">
      {children}
    </Grid>
  );
}

/** A section that takes the full width of a PageGrid. */
export function Wide({ children }: { children: ReactNode }) {
  return <GridSpan columns="full">{children}</GridSpan>;
}

export function PageHeader({
  title,
  description,
  device,
}: {
  title: string;
  description: string;
  device?: Device;
}) {
  return (
    <VStack gap={1}>
      {device && (
        <HStack gap={2} vAlign="center">
          <Text type="label" color="accent">
            {device.name}
          </Text>
          {device.audioLinked && (
            <Badge
              label="Audio mixer output"
              variant="green"
              icon={<Icon icon={AudioLines} size="sm" />}
            />
          )}
        </HStack>
      )}
      <Heading level={1}>{title}</Heading>
      <Text color="secondary">{description}</Text>
    </VStack>
  );
}

export function Section({
  title,
  description,
  end,
  children,
}: {
  title: string;
  description?: ReactNode;
  end?: ReactNode;
  children: ReactNode;
}) {
  return (
    <Card padding={6}>
      <VStack gap={5}>
        <HStack gap={4} hAlign="between" vAlign="start">
          <VStack gap={1}>
            <Heading level={3} accessibilityLevel={2}>
              {title}
            </Heading>
            {description && (
              <Text type="supporting" color="secondary">
                {description}
              </Text>
            )}
          </VStack>
          {end}
        </HStack>
        {children}
      </VStack>
    </Card>
  );
}

function UpdateBanner({ state, run }: { state: AppState | null; run: Run }) {
  const [busy, setBusy] = useState(false);
  const u = state?.update;
  if (!u?.available) return null;
  return (
    <Banner
      status={u.latestIsDev ? "warning" : "success"}
      icon={<Icon icon={Download} />}
      title={
        u.switchToStable
          ? `Switch back to stable RazerLite ${u.latest}`
          : u.latestIsDev
            ? `Development build ${u.latest} is available`
            : `RazerLite ${u.latest} is available`
      }
      description={
        u.switchToStable
          ? `You're on development build ${u.current}. This installs the latest stable release; RazerLite restarts by itself.`
          : `You have ${u.current}. Installing takes a few seconds; RazerLite restarts by itself.`
      }
      collapsible={u.notes ? { defaultIsOpen: false } : false}
      endContent={
        <Button
          label={
            u.installing || busy
              ? "Installing…"
              : u.switchToStable
                ? "Switch to stable"
                : "Install and restart"
          }
          variant="primary"
          size="sm"
          isLoading={u.installing || busy}
          onClick={async () => {
            setBusy(true);
            if (!(await run("update/install"))) setBusy(false);
          }}
        />
      }
    >
      {u.notes ? (
        <Text type="supporting" textWrap="pretty">
          {u.notes}
        </Text>
      ) : undefined}
    </Banner>
  );
}

function FixPermissions() {
  const showToast = useToast();
  const [busy, setBusy] = useState(false);
  return (
    <Button
      label="Fix permissions"
      size="sm"
      variant="primary"
      isLoading={busy}
      onClick={async () => {
        setBusy(true);
        const r = await post("fix-permissions");
        showToast({ body: r.message, type: r.ok ? "info" : "error" });
        setBusy(false);
      }}
    />
  );
}

function StatusBanner({
  state,
  device,
  loadError,
  onRetry,
}: {
  state: AppState | null;
  device?: Device;
  loadError: string | null;
  onRetry: () => void;
}) {
  if (loadError)
    return (
      <Banner
        status="error"
        title="Lost contact with RazerLite"
        description={loadError}
        collapsible={false}
      />
    );
  if (!state) return null;
  const retry = (
    <Button
      label="Scan again"
      size="sm"
      icon={<Icon icon={RefreshCw} size="sm" />}
      onClick={onRetry}
    />
  );
  if (state.devices.length === 0)
    return (
      <Banner
        status="warning"
        collapsible={false}
        title="No supported Razer devices found"
        description={
          state.error ??
          "Plug in your devices (or their dongles), and make sure Razer Synapse is closed."
        }
        endContent={
          state.platform === "linux" && state.error ? <FixPermissions /> : retry
        }
      />
    );
  if (device && !device.responsive)
    return (
      <Banner
        status="warning"
        collapsible={false}
        title={`${device.name} isn't responding`}
        description="It's connected but not answering, usually because it's off or asleep. Move or press it to wake it up."
        endContent={retry}
      />
    );
  return null;
}

// ---------------------------------------------------------------- performance

function PerformancePage({ device, run }: { device: Device; run: Run }) {
  const dev = (path: string, body: object = {}, quiet = false) =>
    run(path, { ...body, device: device.key }, quiet);
  return (
    <VStack gap={6}>
      <PageHeader
        device={device}
        title="Performance"
        description="Sensitivity and report rate. Everything here is stored on the device itself."
      />
      <PageGrid>
        {device.caps.dpi && (
          <Wide>
            <DpiSection device={device} run={dev} />
          </Wide>
        )}
        {device.caps.stages && <StagesSection device={device} run={dev} />}
        {device.caps.polling && <PollingSection device={device} run={dev} />}
      </PageGrid>
    </VStack>
  );
}

function DpiSection({ device, run }: { device: Device; run: Run }) {
  const max = device.caps.dpiMax;
  const [draft, setDraft] = useState(device.dpi || 1600);
  const [busy, setBusy] = useState(false);
  const dirty = useRef(false);
  const marks = useMemo(() => dpiMarks(max), [max]);

  useEffect(() => {
    if (!dirty.current && device.dpi) setDraft(device.dpi);
  }, [device.dpi]);

  const edit = (v: number) => {
    dirty.current = true;
    setDraft(round50(v, max));
  };
  const apply = async () => {
    setBusy(true);
    if (await run("dpi", { dpi: draft })) dirty.current = false;
    setBusy(false);
  };
  const changed = draft !== device.dpi;

  return (
    <Section
      title="Sensitivity"
      description={`Current DPI. Steps of 50, from 100 to ${fmt(max)}.`}
      end={
        <HStack gap={2}>
          {changed && (
            <Button
              label="Reset"
              variant="ghost"
              onClick={() => {
                dirty.current = false;
                setDraft(device.dpi);
              }}
            />
          )}
          <Button
            label="Apply"
            variant="primary"
            isDisabled={!device.responsive || !changed}
            isLoading={busy}
            onClick={apply}
          />
        </HStack>
      }
    >
      <HStack gap={6} vAlign="center">
        <VStack gap={0} width={150}>
          <Text
            type="display-2"
            hasTabularNumbers
            color={changed ? "accent" : "primary"}
          >
            {fmt(draft)}
          </Text>
          <Text type="supporting" color="secondary">
            {changed ? `was ${fmt(device.dpi)} DPI` : "DPI"}
          </Text>
        </VStack>
        <StackItem size="fill">
          <Slider
            label="DPI"
            isLabelHidden
            min={0}
            max={SLIDER_STEPS}
            value={dpiToPos(draft, max)}
            onChange={(p: number) => edit(posToDpi(p, max))}
            valueDisplay="none"
            marks={marks}
            isDisabled={!device.responsive}
          />
        </StackItem>
        <NumberInput
          label="Exact DPI"
          isLabelHidden
          value={draft}
          onChange={edit}
          min={MIN_DPI}
          max={max}
          step={50}
          units="DPI"
          isIntegerOnly
          width={130}
          isDisabled={!device.responsive}
          onEnter={apply}
        />
      </HStack>
    </Section>
  );
}

interface StageDraft {
  on: boolean;
  dpi: number;
}

const DEFAULT_STAGE_DPI = [400, 800, 1600, 3200, 6400];

function stageRows(d: Device): StageDraft[] {
  const rows = DEFAULT_STAGE_DPI.map((x, i) => ({
    on: i < d.stages.length,
    dpi: d.stages[i] ?? x,
  }));
  if (d.stages.length === 0) rows.forEach((r, i) => (r.on = i < 3));
  return rows;
}

function StagesSection({ device, run }: { device: Device; run: Run }) {
  const [rows, setRows] = useState(() => stageRows(device));
  const [busy, setBusy] = useState(false);
  const dirty = useRef(false);
  const max = device.caps.dpiMax;
  // The active stage always follows the device (its DPI button can change it at any time).
  const active = Math.max(0, Math.min(4, (device.activeStage || 1) - 1));

  useEffect(() => {
    if (!dirty.current) setRows(stageRows(device));
  }, [device.stages.join(",")]); // eslint-disable-line react-hooks/exhaustive-deps

  const update = (i: number, patch: Partial<StageDraft>) => {
    dirty.current = true;
    setRows((r) => r.map((row, j) => (j === i ? { ...row, ...patch } : row)));
  };
  const enabledCount = rows.filter((r) => r.on).length;

  const send = async (activeSlot: number, activateOnly: boolean) => {
    const enabled = rows.map((r, i) => ({ ...r, i })).filter((r) => r.on);
    let idx = enabled.findIndex((r) => r.i === activeSlot);
    if (idx < 0) idx = 0;
    setBusy(true);
    const body: Record<string, unknown> = {
      stages: enabled.map((r) => round50(r.dpi, max)),
      active: idx + 1,
    };
    if (activateOnly) body.activateOnly = true;
    if (await run("stages", body)) dirty.current = false;
    setBusy(false);
  };

  return (
    <Section
      title="DPI stages"
      description="Up to five presets. Switch with the DPI button on the mouse, or assign “Cycle DPI stages” to a button."
      end={
        <Button
          label="Save stages"
          variant="primary"
          isDisabled={!device.responsive || enabledCount === 0}
          isLoading={busy}
          onClick={() => send(active, false)}
        />
      }
    >
      <VStack gap={0}>
        {rows.map((row, i) => (
          <VStack gap={0} key={i}>
            {i > 0 && <Divider />}
            <HStack gap={4} vAlign="center" paddingBlock={3}>
              <Switch
                label={`Stage ${i + 1}`}
                isLabelHidden
                value={row.on}
                onChange={(on) => update(i, { on })}
                isDisabled={
                  !device.responsive || (row.on && enabledCount === 1)
                }
              />
              <VStack gap={0} width={84}>
                <Text weight="semibold" color={row.on ? "primary" : "disabled"}>
                  Stage {i + 1}
                </Text>
              </VStack>
              <NumberInput
                label={`Stage ${i + 1} DPI`}
                isLabelHidden
                value={row.dpi}
                onChange={(v) => update(i, { dpi: round50(v, max) })}
                min={MIN_DPI}
                max={max}
                step={50}
                units="DPI"
                isIntegerOnly
                width={140}
                isDisabled={!device.responsive || !row.on}
              />
              <StackItem size="fill">
                <HStack hAlign="end">
                  {row.on && i === active ? (
                    <Badge label="Active" variant="green" />
                  ) : (
                    <Button
                      label="Set active"
                      variant="ghost"
                      size="sm"
                      isDisabled={!device.responsive || !row.on || busy}
                      onClick={() => send(i, true)}
                    />
                  )}
                </HStack>
              </StackItem>
            </HStack>
          </VStack>
        ))}
      </VStack>
    </Section>
  );
}

function PollingSection({ device, run }: { device: Device; run: Run }) {
  const rates = device.caps.pollRates;
  const [busy, setBusy] = useState(false);
  return (
    <Section
      title="Polling rate"
      description={
        rates.some((r) => r > 1000)
          ? "How often the device reports to your PC. Rates above 1,000 Hz depend on the connection; RazerLite reads back what the device really uses."
          : "How often the device reports to your PC."
      }
      end={
        <Text
          type="supporting"
          color="secondary"
          hasTabularNumbers
          textWrap="nowrap"
        >
          {device.polling ? `Now ${fmt(device.polling)} Hz` : ""}
        </Text>
      }
    >
      <SegmentedControl
        label="Polling rate"
        layout="fill"
        value={String(device.polling)}
        isDisabled={!device.responsive || busy}
        onChange={async (v) => {
          setBusy(true);
          await run("polling", { hz: Number(v) });
          setBusy(false);
        }}
      >
        {rates.map((r) => (
          <SegmentedControlItem
            key={r}
            value={String(r)}
            label={r >= 1000 ? `${r / 1000}K` : String(r)}
          />
        ))}
      </SegmentedControl>
    </Section>
  );
}

// ---------------------------------------------------------------- lighting

const EFFECT_LABEL: Record<string, string> = {
  static: "Static",
  spectrum: "Spectrum",
  wave: "Wave",
  wheel: "Wheel",
  breath: "Breathing",
  reactive: "Reactive",
  starlight: "Starlight",
  blinking: "Blinking",
  none: "Off",
};
const EFFECT_HINT: Record<string, string> = {
  static: "One solid colour.",
  spectrum: "Slowly cycles through all colours.",
  wave: "A rainbow that sweeps across.",
  wheel: "A rainbow that spins around.",
  breath: "Fades in and out.",
  reactive: "Lights up where you press, then fades.",
  starlight: "Random keys twinkle.",
  blinking: "Flashes one colour.",
  none: "Lights off.",
};
const SWATCHES = [
  "44D62C",
  "FFFFFF",
  "FF2D2D",
  "FF8A00",
  "FFD400",
  "00E0FF",
  "2D6BFF",
  "B04BFF",
  "FF3EA5",
];

function LightingPage({ device, run }: { device: Device; run: Run }) {
  const dev: Run = (path, body = {}, quiet = false) =>
    run(path, { ...body, device: device.key }, quiet);
  return (
    <VStack gap={6}>
      <PageHeader
        device={device}
        title="Lighting"
        description="Effects apply instantly. RazerLite re-applies them when the device reconnects."
      />
      <PageGrid>
        {device.zones.map((z) => (
          <ZoneCard
            key={z.id}
            zone={z}
            disabled={!device.responsive}
            run={dev}
          />
        ))}
      </PageGrid>
    </VStack>
  );
}

function ZoneCard({
  zone,
  disabled,
  run,
}: {
  zone: Zone;
  disabled: boolean;
  run: Run;
}) {
  const [effect, setEffect] = useState(zone.effect);
  const [c1, setC1] = useState(zone.color1);
  const [c2, setC2] = useState(zone.color2);
  const [variant, setVariant] = useState(zone.variant);
  const [speed, setSpeed] = useState(zone.speed);
  const [direction, setDirection] = useState(zone.direction);
  const [brightness, setBrightness] = useState(
    zone.brightness >= 0 ? zone.brightness : 100,
  );
  const timer = useRef<number | undefined>(undefined);

  const apply = (
    patch: Partial<{
      effect: string;
      color1: string;
      color2: string;
      variant: string;
      speed: number;
      direction: number;
    }>,
    delay = 0,
  ) => {
    const body = {
      zone: zone.id,
      effect,
      color1: c1,
      color2: c2,
      variant,
      speed,
      direction,
      ...patch,
    };
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => run("lighting", body, true), delay);
  };

  const usesColor1 =
    ["static", "reactive", "blinking"].includes(effect) ||
    ((effect === "breath" || effect === "starlight") && variant !== "random");
  const usesColor2 =
    (effect === "breath" || effect === "starlight") && variant === "dual";
  const usesVariant = effect === "breath" || effect === "starlight";
  const usesSpeed = effect === "reactive" || effect === "starlight";
  const usesDirection = effect === "wave" || effect === "wheel";
  const effectOptions = zone.effects.map((e) => ({
    value: e,
    label: EFFECT_LABEL[e] ?? e,
    description: EFFECT_HINT[e],
  }));

  return (
    <Section
      title={zone.label}
      description={EFFECT_HINT[effect]}
      end={
        <Selector
          label={`${zone.label} effect`}
          isLabelHidden
          options={effectOptions}
          value={effect}
          width={200}
          isDisabled={disabled}
          onChange={(v) => {
            if (!v) return;
            setEffect(v);
            apply({ effect: v });
          }}
        />
      }
    >
      <VStack gap={5}>
        {usesVariant && (
          <SegmentedControl
            label="Colours"
            value={variant}
            isDisabled={disabled}
            onChange={(v) => {
              setVariant(v as Zone["variant"]);
              apply({ variant: v });
            }}
          >
            <SegmentedControlItem value="single" label="One colour" />
            <SegmentedControlItem value="dual" label="Two colours" />
            <SegmentedControlItem value="random" label="Random" />
          </SegmentedControl>
        )}
        {usesColor1 && (
          <ColorRow
            label={usesColor2 ? "First colour" : "Colour"}
            value={c1}
            disabled={disabled}
            onChange={(v, delay) => {
              setC1(v);
              apply({ color1: v }, delay);
            }}
          />
        )}
        {usesColor2 && (
          <ColorRow
            label="Second colour"
            value={c2}
            disabled={disabled}
            onChange={(v, delay) => {
              setC2(v);
              apply({ color2: v }, delay);
            }}
          />
        )}
        {usesSpeed && (
          <HStack gap={4} vAlign="center">
            <VStack gap={0} width={120}>
              <Text weight="medium">Speed</Text>
            </VStack>
            <SegmentedControl
              label="Speed"
              value={String(Math.min(3, speed))}
              isDisabled={disabled}
              onChange={(v) => {
                setSpeed(Number(v));
                apply({ speed: Number(v) });
              }}
            >
              <SegmentedControlItem value="1" label="Fast" />
              <SegmentedControlItem value="2" label="Medium" />
              <SegmentedControlItem value="3" label="Slow" />
            </SegmentedControl>
          </HStack>
        )}
        {usesDirection && (
          <HStack gap={4} vAlign="center">
            <VStack gap={0} width={120}>
              <Text weight="medium">Direction</Text>
            </VStack>
            <SegmentedControl
              label="Direction"
              value={String(direction)}
              isDisabled={disabled}
              onChange={(v) => {
                setDirection(Number(v));
                apply({ direction: Number(v) });
              }}
            >
              <SegmentedControlItem
                value="1"
                label="Left"
                icon={<Icon icon={ArrowLeft} size="sm" />}
              />
              <SegmentedControlItem
                value="2"
                label="Right"
                icon={<Icon icon={ArrowRight} size="sm" />}
              />
            </SegmentedControl>
          </HStack>
        )}
        {zone.hasBrightness && (
          <HStack gap={4} vAlign="center">
            <VStack gap={0} width={120}>
              <Text weight="medium">Brightness</Text>
            </VStack>
            <StackItem size="fill">
              <Slider
                label="Brightness"
                isLabelHidden
                min={0}
                max={100}
                step={5}
                value={brightness}
                onChange={(v: number) => setBrightness(v)}
                onChangeEnd={(v: number) =>
                  run("lighting", { zone: zone.id, brightness: v }, true)
                }
                formatValue={(v: number) => `${v}%`}
                isDisabled={disabled}
              />
            </StackItem>
            <VStack gap={0} width={48}>
              <Text weight="semibold" hasTabularNumbers justify="end">
                {brightness}%
              </Text>
            </VStack>
          </HStack>
        )}
      </VStack>
    </Section>
  );
}

export function ColorRow({
  label,
  value,
  disabled,
  onChange,
}: {
  label: string;
  value: string;
  disabled: boolean;
  onChange: (hex: string, delay: number) => void;
}) {
  const [text, setText] = useState(value);
  useEffect(() => setText(value), [value]);
  return (
    <HStack gap={4} vAlign="center" wrap="wrap">
      <VStack gap={0} width={120}>
        <Text weight="medium">{label}</Text>
      </VStack>
      <HStack gap={2} vAlign="center" wrap="wrap">
        {SWATCHES.map((sw) => (
          <Button
            key={sw}
            label={`#${sw}`}
            isIconOnly
            size="sm"
            variant={sw === value.toUpperCase() ? "secondary" : "ghost"}
            isDisabled={disabled}
            icon={
              <Icon
                icon={Circle}
                size="sm"
                style={{ color: `#${sw}`, fill: `#${sw}` }}
              />
            }
            onClick={() => onChange(sw, 0)}
          />
        ))}
        {/* Native colour picker: Astryx has no colour input, and the system dialog is what people expect here. */}
        <input
          type="color"
          aria-label={`${label}, custom`}
          value={`#${value}`}
          disabled={disabled}
          onChange={(e) => onChange(e.target.value.slice(1).toUpperCase(), 200)}
          style={{
            inlineSize: "var(--size-element-md, 32px)",
            blockSize: "var(--size-element-md, 32px)",
            border: "1px solid var(--color-border)",
            borderRadius: "var(--radius-element)",
            background: "transparent",
            padding: 2,
            cursor: "pointer",
          }}
        />
        <TextInput
          label={`${label} hex`}
          isLabelHidden
          value={text}
          width={110}
          isDisabled={disabled}
          startIcon={<Text color="secondary">#</Text>}
          onChange={(v) => setText(v.replace(/[^0-9a-fA-F]/g, "").slice(0, 6))}
          onEnter={() => text.length === 6 && onChange(text.toUpperCase(), 0)}
          onBlur={() =>
            text.length === 6 && text.toUpperCase() !== value.toUpperCase()
              ? onChange(text.toUpperCase(), 0)
              : setText(value)
          }
        />
      </HStack>
    </HStack>
  );
}

// ---------------------------------------------------------------- buttons

const ACTION_OPTIONS = [
  {
    type: "section" as const,
    title: "General",
    options: [
      { value: "Default", label: "Default" },
      { value: "Disabled", label: "Disabled" },
      { value: "KeyCombo", label: "Key combination…" },
    ],
  },
  {
    type: "section" as const,
    title: "Sensitivity",
    options: [
      { value: "DpiCycle", label: "Cycle DPI stages" },
      { value: "DpiUp", label: "DPI stage up" },
      { value: "DpiDown", label: "DPI stage down" },
      { value: "Sniper", label: "Sniper (hold for low DPI)" },
    ],
  },
  {
    type: "section" as const,
    title: "Navigation",
    options: [
      { value: "BrowserBack", label: "Back" },
      { value: "BrowserForward", label: "Forward" },
    ],
  },
  {
    type: "section" as const,
    title: "Media",
    options: [
      { value: "PlayPause", label: "Play / pause" },
      { value: "NextTrack", label: "Next track" },
      { value: "PrevTrack", label: "Previous track" },
      { value: "VolumeUp", label: "Volume up" },
      { value: "VolumeDown", label: "Volume down" },
      { value: "Mute", label: "Mute" },
    ],
  },
  {
    type: "section" as const,
    title: "Mouse",
    options: [
      { value: "LeftClick", label: "Left click" },
      { value: "RightClick", label: "Right click" },
      { value: "MiddleClick", label: "Middle click" },
      { value: "DoubleClick", label: "Double click" },
    ],
  },
];

const BUTTONS: {
  id: ButtonId;
  label: string;
  hint: string;
  icon: typeof Gauge;
}[] = [
  {
    id: "Back",
    label: "Back side button",
    hint: "Rear thumb button · default: Back",
    icon: ChevronsLeft,
  },
  {
    id: "Forward",
    label: "Front side button",
    hint: "Front thumb button · default: Forward",
    icon: ChevronsRight,
  },
  {
    id: "Middle",
    label: "Wheel click",
    hint: "Press the scroll wheel · default: Middle click",
    icon: CircleDot,
  },
];

function ButtonsPage({
  state,
  device,
  run,
}: {
  state: AppState;
  device: Device;
  run: Run;
}) {
  // Local copy so picking “Key combination…” can wait for a keystroke before saving.
  const [map, setMap] = useState(state.buttons);
  const [sniper, setSniper] = useState(state.sniperDpi);

  const save = (next: typeof map, sniperDpi = sniper) =>
    run("buttons", { buttons: next, sniperDpi }, false);

  const setAction = (id: ButtonId, action: string) => {
    const next = { ...map, [id]: { ...map[id], action } };
    setMap(next);
    if (action !== "KeyCombo" || next[id].keys) save(next);
  };
  const setKeys = (id: ButtonId, keys: string) => {
    const next = { ...map, [id]: { action: "KeyCombo", keys } };
    setMap(next);
    save(next);
  };
  const usesSniper = Object.values(map).some((b) => b.action === "Sniper");

  return (
    <VStack gap={6}>
      <PageHeader
        device={device}
        title="Buttons"
        description="Remap the thumb buttons and the wheel click. Left and right click always stay as they are."
      />
      {!state.hookActive && !state.demo && (
        <Banner
          status="warning"
          collapsible={false}
          title="Button remapping isn't active"
          description={
            state.hookProblem ??
            "RazerLite couldn't install its mouse hook. Restart it; if this keeps happening, check whether security software is blocking it."
          }
          endContent={
            state.platform === "linux" ? <FixPermissions /> : undefined
          }
        />
      )}
      <PageGrid>
        <Section
          title="Mapping"
          description="Changes take effect immediately. RazerLite needs to keep running in the tray for these to work."
        >
          <VStack gap={0}>
            {BUTTONS.map((b, i) => (
              <VStack gap={0} key={b.id}>
                {i > 0 && <Divider />}
                <HStack gap={4} vAlign="start" paddingBlock={4}>
                  <Center width={40} height={40} style={iconTile}>
                    <Icon icon={b.icon} color="accent" />
                  </Center>
                  <StackItem size="fill">
                    <VStack gap={0}>
                      <Text weight="semibold">{b.label}</Text>
                      <Text type="supporting" color="secondary">
                        {b.hint}
                      </Text>
                    </VStack>
                  </StackItem>
                  <VStack gap={2} width={280}>
                    <Selector
                      label={`Action for ${b.label}`}
                      isLabelHidden
                      options={ACTION_OPTIONS}
                      value={map[b.id].action}
                      onChange={(v) => v && setAction(b.id, v)}
                      width="100%"
                    />
                    {map[b.id].action === "KeyCombo" && (
                      <KeyCapture
                        value={map[b.id].keys}
                        onCapture={(k) => setKeys(b.id, k)}
                      />
                    )}
                  </VStack>
                </HStack>
              </VStack>
            ))}
          </VStack>
        </Section>

        <Section
          title="Sniper"
          description={
            usesSniper
              ? "While you hold the sniper button, the mouse drops to this DPI."
              : "Assign “Sniper” to a button to temporarily drop to this DPI while you hold it."
          }
          end={
            <Icon
              icon={Crosshair}
              color={usesSniper ? "accent" : "secondary"}
            />
          }
        >
          <HStack gap={3} vAlign="center">
            <NumberInput
              label="Sniper DPI"
              isLabelHidden
              value={sniper}
              onChange={(v) => {
                const d = round50(v);
                setSniper(d);
                save(map, d);
              }}
              min={MIN_DPI}
              max={30000}
              step={50}
              units="DPI"
              isIntegerOnly
              width={160}
            />
          </HStack>
        </Section>
      </PageGrid>
    </VStack>
  );
}

function KeyCapture({
  value,
  onCapture,
}: {
  value: string;
  onCapture: (combo: string) => void;
}) {
  const [listening, setListening] = useState(!value);
  return (
    <VStack gap={2}>
      <TextInput
        label="Key combination"
        isLabelHidden
        isReadOnly
        value={listening ? "" : value ? prettyCombo(value) : ""}
        placeholder={
          listening ? "Press the keys now…" : "Click, then press keys"
        }
        startIcon={
          <Icon
            icon={Keyboard}
            size="sm"
            color={listening ? "accent" : "secondary"}
          />
        }
        hasAutoFocus={!value}
        onFocus={() => setListening(true)}
        onBlur={() => setListening(false)}
        onKeyDown={(e) => {
          e.preventDefault();
          e.stopPropagation();
          const combo = comboFromEvent(e);
          if (!combo) return;
          setListening(false);
          onCapture(combo);
          (e.target as HTMLInputElement).blur();
        }}
      />
      {value && !listening && (
        <HStack gap={2} vAlign="center">
          <Text type="supporting" color="secondary">
            Sends
          </Text>
          <Kbd
            keys={value
              .split("+")
              .map((p) => prettyCombo(p))
              .join("+")}
          />
        </HStack>
      )}
    </VStack>
  );
}

// ---------------------------------------------------------------- power

function PowerPage({ device, run }: { device: Device; run: Run }) {
  const [minutes, setMinutes] = useState(
    device.idleSeconds > 0 ? Math.round(device.idleSeconds / 60) : 5,
  );
  useEffect(() => {
    if (device.idleSeconds > 0) setMinutes(Math.round(device.idleSeconds / 60));
  }, [device.idleSeconds]);
  const hasBattery = device.responsive && device.battery >= 0;
  const low = hasBattery && device.battery <= 15 && !device.charging;

  return (
    <VStack gap={6}>
      <PageHeader
        device={device}
        title="Power"
        description={
          device.headset
            ? "Battery level of the headset."
            : "Battery and sleep behaviour for wireless use."
        }
      />
      <PageGrid>
        {device.caps.battery && (
          <Section
            title="Battery"
            end={
              hasBattery && device.charging ? (
                <Badge
                  label="Charging"
                  variant="green"
                  icon={<Icon icon={BatteryCharging} size="sm" />}
                />
              ) : low ? (
                <Badge label="Low" variant="warning" />
              ) : undefined
            }
          >
            {hasBattery ? (
              <HStack gap={6} vAlign="center">
                <VStack gap={0} width={150}>
                  <Text type="display-2" hasTabularNumbers>
                    {device.battery}%
                  </Text>
                  <Text type="supporting" color="secondary">
                    {device.charging ? "Charging over USB" : "Remaining"}
                  </Text>
                </VStack>
                <StackItem size="fill">
                  <ProgressBar
                    label="Battery level"
                    isLabelHidden
                    value={device.battery}
                    variant={low ? "warning" : "accent"}
                  />
                </StackItem>
              </HStack>
            ) : (
              <Text color="secondary">
                Battery level is shown once the device responds.
              </Text>
            )}
          </Section>
        )}
        {device.caps.idle && (
          <Section
            title="Sleep timer"
            description="The device goes to sleep after this much inactivity. Shorter saves battery; any movement wakes it again."
            end={
              <Text weight="semibold" hasTabularNumbers>
                {minutes} min
              </Text>
            }
          >
            <Slider
              label="Sleep after"
              isLabelHidden
              min={1}
              max={15}
              step={1}
              value={minutes}
              onChange={(v: number) => setMinutes(v)}
              onChangeEnd={(v: number) =>
                run("idle", { device: device.key, seconds: v * 60 })
              }
              formatValue={(v: number) => `${v} min`}
              marks={[1, 5, 10, 15].map((v) => ({
                value: v,
                label: `${v} min`,
              }))}
              isDisabled={!device.responsive || device.idleSeconds < 0}
            />
          </Section>
        )}
      </PageGrid>
    </VStack>
  );
}

// ---------------------------------------------------------------- settings

function SettingsPage({ state, run }: { state: AppState; run: Run }) {
  const [scanning, setScanning] = useState(false);
  const [checking, setChecking] = useState(false);
  const [confirmDev, setConfirmDev] = useState(false);
  const u = state.update;
  return (
    <VStack gap={6}>
      <PageHeader
        title="Settings"
        description="How RazerLite runs on this PC."
      />
      <PageGrid>
        <Section title="App">
          <VStack gap={5}>
            <Switch
              label="Start with Windows"
              description="Starts quietly in the tray so remapped buttons and lighting work right after you sign in."
              value={state.autostart}
              onChange={(v) => run("options", { autostart: v })}
              labelPosition="start"
              labelSpacing="spread"
              width="100%"
            />
            <Divider />
            <Switch
              label="Restore settings when a device connects"
              description="Re-applies your last DPI, polling rate and lighting whenever a device or dongle reconnects."
              value={state.reapply}
              onChange={(v) => run("options", { reapply: v })}
              labelPosition="start"
              labelSpacing="spread"
              width="100%"
            />
          </VStack>
        </Section>

        <Section
          title="Updates"
          description={
            u?.available
              ? `Version ${u.latest} is available.`
              : u?.error
                ? u.error
                : u?.checked
                  ? `You're on the latest version (checked at ${u.checked}).`
                  : `You're running version ${state.version}.`
          }
          end={
            <Button
              label="Check now"
              icon={<Icon icon={RefreshCw} size="sm" />}
              isLoading={checking}
              onClick={async () => {
                setChecking(true);
                await run("update/check");
                setChecking(false);
              }}
            />
          }
        >
          <VStack gap={5}>
            <Switch
              label="Check for updates automatically"
              description="Looks at GitHub Releases when RazerLite starts and every 6 hours. Nothing is installed without your click."
              value={state.autoUpdate}
              onChange={(v) => run("options", { autoUpdate: v })}
              labelPosition="start"
              labelSpacing="spread"
              width="100%"
            />
            <Divider />
            <Switch
              label="Development builds"
              description="Get the newest builds from the dev branch, before they become a release."
              value={state.devChannel}
              onChange={(v) =>
                v ? setConfirmDev(true) : run("options", { devChannel: false })
              }
              labelPosition="start"
              labelSpacing="spread"
              width="100%"
            />
            {state.devChannel && (
              <Banner
                status="warning"
                collapsible={false}
                title="You're on the development channel"
                description="Dev builds are tested automatically but not by hand. They can have bugs, and in rare cases send a device a setting it doesn't like (unplugging it resets that). Turn this off to go back to the latest stable release."
              />
            )}
          </VStack>
          <AlertDialog
            isOpen={confirmDev}
            onOpenChange={setConfirmDev}
            title="Switch to development builds?"
            description="Development builds come straight from the dev branch. They're built and self-tested automatically, but nobody has tried them on real hardware yet: features can be unfinished or broken, and a bug could send a device a setting it doesn't expect. You can switch back to stable at any time."
            actionLabel="Use development builds"
            actionVariant="primary"
            onAction={async () => {
              setConfirmDev(false);
              await run("options", { devChannel: true });
            }}
          />
        </Section>

        <Section
          title="Devices"
          end={
            <Button
              label="Scan again"
              icon={<Icon icon={RefreshCw} size="sm" />}
              isLoading={scanning}
              onClick={async () => {
                setScanning(true);
                await run("reconnect");
                setScanning(false);
              }}
            />
          }
        >
          <VStack gap={0}>
            {state.devices.length === 0 && (
              <Text color="secondary">No supported devices connected.</Text>
            )}
            {state.devices.map((d, i) => (
              <VStack gap={0} key={d.key}>
                {i > 0 && <Divider />}
                <HStack gap={3} vAlign="center" paddingBlock={3}>
                  <Icon icon={TYPE_ICON[d.type] ?? Box} color="secondary" />
                  <StackItem size="fill">
                    <VStack gap={0}>
                      <Text weight="medium">{d.name}</Text>
                      <Text type="supporting" color="secondary">
                        {d.connection} · USB ID 1532:{d.pid}
                        {d.firmware ? ` · firmware ${d.firmware}` : ""}
                      </Text>
                    </VStack>
                  </StackItem>
                  <StatusDot
                    variant={d.responsive ? "success" : "warning"}
                    label={d.responsive ? "Connected" : "Not responding"}
                    tooltip={d.responsive ? "Connected" : "Not responding"}
                  />
                </HStack>
              </VStack>
            ))}
            {state.unsupported.length > 0 && (
              <>
                <Divider />
                <VStack gap={1} paddingBlockStart={3}>
                  <Text weight="medium">Also connected, not supported</Text>
                  {state.unsupported.map((u2) => (
                    <Text key={u2} type="supporting" color="secondary">
                      {u2}
                    </Text>
                  ))}
                </VStack>
              </>
            )}
          </VStack>
        </Section>
      </PageGrid>
      <Text type="supporting" color="secondary">
        RazerLite talks to devices with the open protocol documented by the
        OpenRazer project; its device list comes from OpenRazer too. Settings
        live in %APPDATA%\RazerLite.
      </Text>
    </VStack>
  );
}
