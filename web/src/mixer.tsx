// Audio mixer: virtual Game / Chat / Media outputs with their own volumes and ChatMix, like SteelSeries Sonar.
import { useEffect, useState } from "react";
import { VStack, HStack, StackItem } from "@astryxdesign/core/Layout";
import { Text } from "@astryxdesign/core/Text";
import { Switch } from "@astryxdesign/core/Switch";
import { Slider } from "@astryxdesign/core/Slider";
import { Selector } from "@astryxdesign/core/Selector";
import { TextInput } from "@astryxdesign/core/TextInput";
import { Button } from "@astryxdesign/core/Button";
import { Badge } from "@astryxdesign/core/Badge";
import { Banner } from "@astryxdesign/core/Banner";
import { ProgressBar } from "@astryxdesign/core/ProgressBar";
import { Icon } from "@astryxdesign/core/Icon";
import {
  Gamepad2,
  MessageSquare,
  Music,
  Volume2,
  VolumeX,
  Download,
  PenLine,
  RefreshCw,
  Headphones,
  X,
  Plus,
} from "lucide-react";
import type { AppState, AudioChannel, AudioState } from "./api";
import { PageHeader, PageGrid, Wide, Section, type Run } from "./App";

const CH_ICON = { game: Gamepad2, chat: MessageSquare, media: Music };
const CH_HINT = {
  game: "Games and everything else: this becomes the default output.",
  chat: "Pick this as the output in Discord, Teams or Zoom.",
  media: "Pick this in Spotify, your browser or a music player.",
};
const APP_HINT = {
  game: "",
  chat: "These apps play straight on your headset with the Chat volume. Add your chat apps.",
  media:
    "These apps play straight on your headset with the Media volume. Add your music and video apps.",
};

const appLabel = (exe: string) =>
  exe.replace(/\.exe$/, "").replace(/^./, (c) => c.toUpperCase());

/** Apps that belong to a channel without a device of its own (Windows). */
function AppList({
  c,
  all,
  others,
  run,
  disabled,
}: {
  c: AudioChannel;
  all: string[];
  others: string[];
  run: Run;
  disabled: boolean;
}) {
  const [typed, setTyped] = useState("");
  const save = (apps: string[]) =>
    run("audio", { channels: { [c.id]: { apps } } }, true);
  const add = (exe: string) => {
    const e = exe.trim().toLowerCase();
    if (!e) return;
    const name = e.endsWith(".exe") ? e : `${e}.exe`;
    if (!c.apps.includes(name)) save([...c.apps, name]);
    setTyped("");
  };
  const playing = all.filter((x) => !c.apps.includes(x) && !others.includes(x));
  return (
    <VStack gap={3}>
      <Text type="supporting" color="secondary">
        {APP_HINT[c.id]}
      </Text>
      <HStack gap={2} wrap="wrap">
        {c.apps.map((x) => (
          <Button
            key={x}
            size="sm"
            variant={all.includes(x) ? "secondary" : "ghost"}
            label={appLabel(x)}
            icon={<Icon icon={X} size="sm" />}
            isDisabled={disabled}
            onClick={() => save(c.apps.filter((y) => y !== x))}
          />
        ))}
        {c.apps.length === 0 && <Text color="secondary">No apps yet.</Text>}
      </HStack>
      <HStack gap={2} vAlign="end" wrap="wrap">
        {playing.length > 0 && (
          <Selector
            label="Add an app that's playing"
            options={[
              { value: "", label: "Pick an app…" },
              ...playing.map((x) => ({ value: x, label: appLabel(x) })),
            ]}
            value=""
            width={220}
            isDisabled={disabled}
            onChange={(v) => v && add(v)}
          />
        )}
        <TextInput
          label="Or type its exe name"
          placeholder={c.id === "media" ? "spotify.exe" : "discord.exe"}
          value={typed}
          width={180}
          isDisabled={disabled}
          onChange={setTyped}
          onKeyDown={(e) => e.key === "Enter" && add(typed)}
        />
        <Button
          label="Add"
          isIconOnly
          size="sm"
          variant="secondary"
          icon={<Icon icon={Plus} size="sm" />}
          isDisabled={disabled || !typed.trim()}
          onClick={() => add(typed)}
        />
      </HStack>
    </VStack>
  );
}

function ChannelCard({
  a,
  c,
  platform,
  run,
  disabled,
}: {
  a: AudioState;
  c: AudioChannel;
  platform: string;
  run: Run;
  disabled: boolean;
}) {
  const [name, setName] = useState(c.name);
  const [vol, setVol] = useState(c.volume);
  useEffect(() => setName(c.name), [c.name]);
  useEffect(() => setVol(c.volume), [c.volume]);
  const set = (patch: object, quiet = true) =>
    run("audio", { channels: { [c.id]: patch } }, quiet);
  const cables = a.endpoints.filter((e) => e.id !== a.outputResolved);
  const assigned = a.endpoints.find((e) => e.id === c.endpoint);
  return (
    <Section
      title={c.name}
      description={
        platform === "windows" && c.mode !== "device" && c.id !== "game"
          ? "Apps go straight to your headset; RazerLite sets their volume."
          : CH_HINT[c.id]
      }
      end={
        <Icon
          icon={CH_ICON[c.id]}
          color={a.running && !c.muted ? "accent" : "secondary"}
        />
      }
    >
      <VStack gap={4}>
        <TextInput
          label="Name"
          value={name}
          isDisabled={disabled}
          onChange={(v) => setName(v.slice(0, 32))}
          onBlur={() => name.trim() !== c.name && set({ name }, false)}
          onKeyDown={(e) =>
            e.key === "Enter" && (e.target as HTMLInputElement).blur()
          }
        />
        {platform === "windows" &&
          (c.id === "game" ||
            c.mode === "device" ||
            cables.some((e) => e.cable && e.cable !== "game")) && (
            <Selector
              label={
                c.id === "game" ? "Virtual output" : "Virtual output (or apps)"
              }
              options={[
                {
                  value: "",
                  label: c.id === "game" ? "None" : "None: use the apps below",
                },
                ...cables.map((e) => ({ value: e.id, label: e.name })),
              ]}
              value={c.endpoint && assigned ? c.endpoint : ""}
              isDisabled={disabled}
              onChange={(v) => v != null && set({ endpoint: v }, false)}
            />
          )}
        {platform === "windows" && c.id !== "game" && c.mode !== "device" && (
          <AppList
            c={c}
            all={a.apps}
            others={a.channels
              .filter((x) => x.id !== c.id)
              .flatMap((x) => x.apps)}
            run={run}
            disabled={disabled}
          />
        )}
        <HStack gap={3} vAlign="center">
          <Button
            label={c.muted ? "Unmute" : "Mute"}
            isIconOnly
            size="sm"
            variant={c.muted ? "secondary" : "ghost"}
            icon={<Icon icon={c.muted ? VolumeX : Volume2} size="sm" />}
            isDisabled={disabled}
            onClick={() => set({ muted: !c.muted })}
          />
          <StackItem size="fill">
            <Slider
              label={`${c.name} volume`}
              isLabelHidden
              min={0}
              max={100}
              step={1}
              value={vol}
              isDisabled={disabled}
              formatValue={(v: number) => `${v}%`}
              onChange={(v: number) => {
                setVol(v);
                set({ volume: v });
              }}
            />
          </StackItem>
          <VStack gap={0} width={44}>
            <Text weight="semibold" hasTabularNumbers justify="end">
              {vol}%
            </Text>
          </VStack>
        </HStack>
        <ProgressBar
          label={`${c.name} level`}
          isLabelHidden
          value={Math.min(100, Math.round(Math.sqrt(c.peak) * 100))}
          variant="accent"
        />
      </VStack>
    </Section>
  );
}

export function MixerPage({ state, run }: { state: AppState; run: Run }) {
  const a = state.audio!;
  const [mix, setMix] = useState(a.chatmix);
  useEffect(() => setMix(a.chatmix), [a.chatmix]);
  // The demo shows the Windows setup (VB-Audio cables, apps per channel).
  const platform = state.demo ? "windows" : (state.platform ?? "");
  const off = !a.enabled;
  const physical = a.endpoints.filter(
    (e) => !a.channels.some((c) => c.endpoint === e.id) && !e.cable,
  );
  const device = (usb: string | null) =>
    usb
      ? state.devices.find(
          (d) =>
            d.vid &&
            d.pid &&
            `${d.vid}:${d.pid}`.toUpperCase() === usb.toUpperCase(),
        )
      : undefined;
  const out = a.endpoints.find((e) => e.id === a.outputResolved);
  const outDevice = device(out?.usb ?? null);
  const missing = (id: string) => a.missing.includes(id);

  if (!a.supported) {
    return (
      <VStack gap={6}>
        <PageHeader
          title="Audio mixer"
          description="Separate outputs for Game, Chat and Media, each with its own volume, and ChatMix."
        />
        <Banner
          status="info"
          title="Not available here"
          description={
            platform === "macos"
              ? "Virtual audio devices need a driver like BlackHole on macOS; that comes in a later version."
              : "PipeWire or PulseAudio (pactl) wasn’t found."
          }
        />
      </VStack>
    );
  }

  return (
    <VStack gap={6}>
      <PageHeader
        title="Audio mixer"
        description="Separate outputs for Game, Chat and Media, like SteelSeries Sonar. Apps play into them; RazerLite mixes them into your headset or speakers with their own volumes, and ChatMix balances game and chat."
      />
      <PageGrid>
        <Wide>
          <Section
            title="Virtual audio devices"
            end={
              a.enabled ? (
                <Badge
                  label={a.running ? "On" : "Starting…"}
                  variant={a.running ? "green" : "warning"}
                />
              ) : undefined
            }
          >
            <VStack gap={4}>
              <Switch
                label="Use virtual audio devices"
                description={
                  a.enabled
                    ? "Turning this off stops the mixer and puts your default output back."
                    : "Works with any headset or speakers, connected to RazerLite or not."
                }
                value={a.enabled}
                onChange={(on: boolean) => run("audio", { enabled: on })}
              />
              {a.error && a.enabled && (
                <Banner status="warning" title="Audio" description={a.error} />
              )}
            </VStack>
          </Section>
        </Wide>

        {a.needsDrivers &&
          (missing("game") || !a.cables.includes("chat") || a.task) && (
            <Wide>
              <Section
                title="Setup"
                description="Windows needs a driver for virtual outputs. RazerLite uses VB-Audio's virtual cables: signed drivers that games and anti-cheat accept. Windows asks once to allow the install."
                end={
                  <Button
                    label="Check again"
                    isIconOnly
                    size="sm"
                    variant="ghost"
                    icon={<Icon icon={RefreshCw} size="sm" />}
                    onClick={() => run("audio/refresh", {}, true)}
                  />
                }
              >
                <VStack gap={4}>
                  {a.task && (
                    <Banner
                      status={
                        a.task.busy
                          ? "info"
                          : a.task.message.startsWith("⚠")
                            ? "warning"
                            : "success"
                      }
                      title={a.task.busy ? "Working…" : "Setup"}
                      description={a.task.message.replace(/^⚠ /, "")}
                    />
                  )}
                  <HStack gap={4} vAlign="center" wrap="wrap">
                    <StackItem size="fill">
                      <VStack gap={0}>
                        <Text weight="semibold">
                          VB-CABLE: {a.channels[0].name}
                        </Text>
                        <Text type="supporting" color="secondary">
                          Free. RazerLite downloads it from vb-audio.com and
                          installs it.
                        </Text>
                      </VStack>
                    </StackItem>
                    {missing("game") ? (
                      <Button
                        label="Install"
                        variant="primary"
                        icon={<Icon icon={Download} size="sm" />}
                        isDisabled={!!a.task?.busy}
                        onClick={() => run("audio/install", { what: "cable" })}
                      />
                    ) : (
                      <Badge label="Installed" variant="green" />
                    )}
                  </HStack>
                  <HStack gap={4} vAlign="center" wrap="wrap">
                    <StackItem size="fill">
                      <VStack gap={0}>
                        <Text weight="semibold">
                          Optional: VB-CABLE A+B, separate {a.channels[1].name}{" "}
                          and {a.channels[2].name} devices
                        </Text>
                        <Text type="supporting" color="secondary">
                          Not needed: without it your chat and music apps are
                          sorted by app (see below). Want real devices for them
                          too? It's donationware: get it on vb-audio.com
                          (RazerLite opens the page), then press Install;
                          RazerLite finds it in your Downloads folder.
                        </Text>
                      </VStack>
                    </StackItem>
                    {!a.cables.includes("chat") ? (
                      <Button
                        label="Install"
                        variant="secondary"
                        icon={<Icon icon={Download} size="sm" />}
                        isDisabled={!!a.task?.busy}
                        onClick={() => run("audio/install", { what: "ab" })}
                      />
                    ) : (
                      <Badge label="Installed" variant="green" />
                    )}
                  </HStack>
                </VStack>
              </Section>
            </Wide>
          )}

        {a.channels.map((c) => (
          <ChannelCard
            key={c.id}
            a={a}
            c={c}
            platform={platform}
            run={run}
            disabled={false}
          />
        ))}

        <Section
          title="ChatMix"
          description="Slide towards Game to hear less chat, towards Chat to hear less game. In the middle both play at full volume."
        >
          <VStack gap={3}>
            <Slider
              label="ChatMix"
              isLabelHidden
              min={-100}
              max={100}
              step={5}
              value={mix}
              marks={[
                { value: -100, label: a.channels[0].name },
                { value: 0 },
                { value: 100, label: a.channels[1].name },
              ]}
              formatValue={(v: number) =>
                v === 0
                  ? "Balanced"
                  : v < 0
                    ? `${a.channels[1].name} ${100 + v}%`
                    : `${a.channels[0].name} ${100 - v}%`
              }
              onChange={(v: number) => {
                setMix(v);
                run("audio", { chatmix: v }, true);
              }}
            />
            <HStack hAlign="center">
              <Button
                label="Balance"
                size="sm"
                variant="ghost"
                isDisabled={mix === 0}
                onClick={() => (setMix(0), run("audio", { chatmix: 0 }, true))}
              />
            </HStack>
          </VStack>
        </Section>

        <Section
          title="Output"
          description="Where the mix plays."
          end={
            outDevice ? (
              <Badge
                label={outDevice.name.replace(/^(Razer|Fractal Design) /, "")}
                variant="green"
                icon={<Icon icon={Headphones} size="sm" />}
              />
            ) : undefined
          }
        >
          <VStack gap={4}>
            <Selector
              label="Play the mix on"
              options={[
                {
                  value: "",
                  label:
                    "The default output from before" +
                    (out && !a.output ? ` (${out.name})` : ""),
                },
                ...physical.map((e) => ({ value: e.id, label: e.name })),
              ]}
              value={a.output}
              onChange={(v) => v != null && run("audio", { output: v })}
            />
            <Switch
              label={
                platform === "windows"
                  ? `Make ${a.channels[0].name} the default output and ${a.channels[1].name} the default for calls`
                  : `Make ${a.channels[0].name} the default output`
              }
              description="So apps you haven't set up still go through the mixer."
              value={a.setDefaults}
              onChange={(on: boolean) => run("audio", { setDefaults: on })}
            />
            {platform === "windows" && (
              <HStack>
                <Button
                  label="Apply names in Windows"
                  variant="secondary"
                  icon={<Icon icon={PenLine} size="sm" />}
                  isDisabled={!!a.task?.busy || a.missing.length === 3}
                  onClick={() => run("audio/rename")}
                />
              </HStack>
            )}
          </VStack>
        </Section>
      </PageGrid>
      {off && (
        <Text type="supporting" color="secondary">
          The mixer is off: settings above are kept for when you switch it on.
        </Text>
      )}
    </VStack>
  );
}
