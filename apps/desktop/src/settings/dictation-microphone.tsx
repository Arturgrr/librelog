import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQuery } from "@tanstack/react-query";
import { Channel } from "@tauri-apps/api/core";
import { platform } from "@tauri-apps/plugin-os";
import { useState } from "react";

import {
  commands as dictation,
  type LevelSource,
  type LevelUpdate,
} from "@anlg/plugin-dictation";
import { commands as transcription } from "@anlg/plugin-transcription";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";
import { cn } from "@anlg/utils";

import { parseInputChannels } from "~/dictation/input-channels";
import { restartMacAudio } from "~/dictation/restart-audio";
import { AudioDeviceRow } from "~/settings/general/audio-settings";
import { OwnVoiceSetting } from "~/settings/own-voice";
import { useSetSettingValue } from "~/settings/queries";
import {
  SETTING_CONTROL_CLASS,
  SettingRow,
  SettingSwitchRow,
} from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";
import { usePermission } from "~/shared/hooks/usePermissions";
import { useListener } from "~/stt/contexts";

/**
 * The dictation microphone, the one it actually records from when a
 * Bluetooth default is passed over, and its live level.
 */
export function DictationMicrophoneSettings() {
  const os = platform();
  // Linux opens microphones through ALSA, whose names never match the
  // system's device names, so a Bluetooth default cannot be replaced there.
  const swaps = os === "macos" || os === "windows";
  const microphone = useConfigValue("microphone_device");
  const setMicrophone = useSetSettingValue("microphone_device");
  const avoidBluetooth = useConfigValue("dictation_avoid_bluetooth_microphone");
  const setAvoidBluetooth = useSetSettingValue(
    "dictation_avoid_bluetooth_microphone",
  );
  const microphones = useQuery({
    queryKey: ["microphone-devices"],
    queryFn: async () => {
      const result = await transcription.listMicrophoneDevices();
      if (result.status === "error") throw new Error(result.error);
      return result.data;
    },
    refetchInterval: 3_000,
  });
  const choice = useQuery({
    queryKey: ["dictation-microphone", microphone, avoidBluetooth],
    queryFn: async () => {
      const result = await dictation.dictationMicrophone(
        microphone || null,
        avoidBluetooth,
      );
      if (result.status === "error") throw new Error(result.error);
      return result.data;
    },
    enabled: swaps,
    refetchInterval: 3_000,
  });
  const used = choice.data?.device;
  const passedOver = choice.data?.passedOver;
  const voiceIsolation = useConfigValue("dictation_voice_isolation");
  const setVoiceIsolation = useSetSettingValue("dictation_voice_isolation");
  const noiseReduction = useConfigValue("dictation_noise_reduction");
  const setNoiseReduction = useSetSettingValue("dictation_noise_reduction");

  return (
    <div className="flex flex-col gap-2">
      <AudioDeviceRow
        title={<Trans>Microphone</Trans>}
        description={
          <Trans>Choose the microphone that captures your voice.</Trans>
        }
        value={microphone}
        devices={microphones.data ?? []}
        onChange={setMicrophone}
      />
      <InputChannelRow device={microphone || null} />
      {used && passedOver ? (
        <p className="text-muted-foreground text-xs">
          <Trans>
            Using {used} instead of {passedOver} so your music keeps its
            quality.
          </Trans>
        </p>
      ) : null}
      {swaps && choice.isPending ? null : (
        // Restarts on the microphone a newly connected headset gives way to.
        <MicrophoneLevel
          key={`${microphone}:${avoidBluetooth}:${used ?? ""}`}
          device={microphone || null}
          avoidBluetooth={avoidBluetooth}
        />
      )}
      {swaps ? (
        <SettingSwitchRow
          id="avoid-bluetooth-microphone"
          title={<Trans>Avoid Bluetooth headset microphone</Trans>}
          description={
            <Trans>
              When your default microphone is a Bluetooth headset, dictate and
              narrate annotations with your computer's built-in or wired
              microphone instead, so what plays in the headset doesn't drop to
              call quality. A microphone you choose above is always used.
            </Trans>
          }
          checked={avoidBluetooth}
          onChange={setAvoidBluetooth}
        />
      ) : null}
      {os === "macos" || os === "linux" ? (
        <ClamshellMicrophoneRow devices={microphones.data ?? []} />
      ) : null}
      {os === "macos" ? (
        <SettingSwitchRow
          id="voice-isolation"
          title={<Trans>Voice isolation</Trans>}
          description={
            <Trans>
              Record dictation through Apple's voice processing, so you can turn
              on Voice Isolation in Control Center's Mic Mode and cut background
              noise. macOS may lower other audio while the microphone is open.
              If it can't start, dictation records as usual.
            </Trans>
          }
          checked={voiceIsolation}
          onChange={setVoiceIsolation}
        />
      ) : (
        <SettingSwitchRow
          id="noise-reduction"
          title={<Trans>Noise reduction</Trans>}
          description={
            <Trans>
              Cut steady background noise, such as fans, hum and traffic, from
              your voice before dictation is transcribed. Meetings record as
              usual.
            </Trans>
          }
          checked={noiseReduction}
          onChange={setNoiseReduction}
        />
      )}
      <OwnVoiceSetting
        setting="dictation_own_voice_only"
        id="own-voice-only"
        title={<Trans>Keep only my voice (experimental)</Trans>}
        description={
          <Trans>
            Compares what the microphone hears with your voiceprint and silences
            stretches where someone else talks. People talking over you stay,
            and so does anything it isn't sure about. Runs on this device.
          </Trans>
        }
      />
    </div>
  );
}

/**
 * Which input of an audio interface Librelog records, offered only for a
 * microphone with more than one; the mix of all of them records otherwise.
 * Asked only with microphone access, so it never prompts.
 */
function InputChannelRow({ device }: { device: string | null }) {
  const { t } = useLingui();
  const mac = platform() === "macos";
  const permission = usePermission("microphone");
  const stored = useConfigValue("microphone_input_channels");
  const setStored = useSetSettingValue("microphone_input_channels");
  const microphone = useQuery({
    queryKey: ["microphone-channels", device],
    queryFn: async () => {
      const result = await dictation.microphoneChannels(device);
      if (result.status === "error") throw new Error(result.error);
      return result.data;
    },
    enabled: !mac || permission.status === "authorized",
    refetchInterval: 10_000,
  });
  const opened = microphone.data;
  if (!opened || opened.channels < 2) return null;

  const chosen = parseInputChannels(stored);
  const input = chosen[opened.device];
  const value =
    input !== undefined && input <= opened.channels ? String(input) : "all";
  const choose = (option: string) => {
    const others = Object.fromEntries(
      Object.entries(chosen).filter(([name]) => name !== opened.device),
    );
    setStored(
      JSON.stringify(
        option === "all"
          ? others
          : { ...others, [opened.device]: Number(option) },
      ),
    );
  };

  return (
    <SettingRow
      id="microphone-input-channel"
      title={<Trans>Input channel</Trans>}
      description={
        <Trans>
          {opened.device} has {opened.channels} inputs. Mixed, the one with your
          voice counts most. Pick one to record nothing from the others.
        </Trans>
      }
    >
      {(labelProps) => (
        <Select value={value} onValueChange={choose}>
          <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value="all">{t`All inputs, mixed`}</SelectItem>
            {Array.from({ length: opened.channels }, (_, index) => (
              <SelectItem key={index} value={String(index + 1)}>
                {t`Input ${index + 1}`}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      )}
    </SettingRow>
  );
}

const KEEP_OPEN_SECONDS = [0, 5, 10, 30, 60];

/**
 * How long the microphone stays open after a dictation, so a quick next one
 * starts at once; "Keep microphone ready" keeps it open regardless.
 */
export function DictationKeepMicrophoneOpen() {
  const { t } = useLingui();
  const seconds = useConfigValue("dictation_keep_microphone_open_seconds");
  const setSeconds = useSetSettingValue(
    "dictation_keep_microphone_open_seconds",
  );
  const value = KEEP_OPEN_SECONDS.includes(seconds) ? seconds : 0;
  const label = (option: number) =>
    option === 0 ? t`Off` : option === 60 ? t`1 minute` : t`${option} seconds`;

  return (
    <SettingRow
      id="keep-microphone-open"
      title={<Trans>Keep microphone open after dictating</Trans>}
      description={
        <Trans>
          Leaves the microphone open for a moment after each dictation, so the
          next one starts at once. Your system's microphone indicator turns off
          when the time is up.
        </Trans>
      }
    >
      {(labelProps) => (
        <Select
          value={String(value)}
          onValueChange={(option) => setSeconds(Number(option))}
        >
          <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {KEEP_OPEN_SECONDS.map((option) => (
              <SelectItem key={option} value={String(option)}>
                {label(option)}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      )}
    </SettingRow>
  );
}

/**
 * Shows the live level only where opening the microphone is safe: with
 * access already granted, so it never prompts, and with no meeting
 * recording it.
 */
function MicrophoneLevel({
  device,
  avoidBluetooth,
}: {
  device: string | null;
  avoidBluetooth: boolean;
}) {
  const mac = platform() === "macos";
  const permission = usePermission("microphone");
  const meetingActive = useListener(
    (state) => state.live.status !== "inactive" || state.live.loading,
  );
  const [attempt, setAttempt] = useState(0);

  if (mac && permission.status !== "authorized") {
    if (permission.status === undefined) return null;
    return (
      <div className="flex items-center justify-between gap-4">
        <p className="text-muted-foreground text-xs">
          <Trans>Allow microphone access to check its level here.</Trans>
        </p>
        <Button
          size="sm"
          variant="outline"
          disabled={permission.isPending}
          onClick={() =>
            permission.status === "denied"
              ? void permission.open()
              : permission.request()
          }
        >
          <Trans>Allow access</Trans>
        </Button>
      </div>
    );
  }
  if (meetingActive) {
    return (
      <p className="text-muted-foreground text-xs">
        <Trans>The microphone level shows once your meeting ends.</Trans>
      </p>
    );
  }
  return (
    <LiveLevel
      key={attempt}
      device={device}
      avoidBluetooth={avoidBluetooth}
      onRetry={() => setAttempt((attempt) => attempt + 1)}
    />
  );
}

// Starts and stops the meter one change at a time, so a stop never
// overtakes the start it ends.
let meter: Promise<unknown> = Promise.resolve();

function queueMeter(step: () => Promise<unknown>) {
  meter = meter
    .then(step)
    .catch((error: unknown) =>
      console.warn("[dictation] the microphone level failed", error),
    );
}

function LiveLevel({
  device,
  avoidBluetooth,
  onRetry,
}: {
  device: string | null;
  avoidBluetooth: boolean;
  onRetry: () => void;
}) {
  const [peak, setPeak] = useState(0);
  const [state, setState] = useState<
    "starting" | LevelSource | "ended" | "failed"
  >("starting");

  useMountEffect(() => {
    let mounted = true;
    queueMeter(async () => {
      if (!mounted) return;
      const levels = new Channel<LevelUpdate>((update) => {
        if (!mounted) return;
        if (update.type === "level") {
          setPeak(update.peak);
        } else {
          setPeak(0);
          setState((state) => (state === "inUse" ? state : "ended"));
        }
      });
      const result = await dictation.startInputLevel(
        device,
        avoidBluetooth,
        levels,
      );
      if (!mounted) return;
      if (result.status === "error") {
        setState("failed");
        return;
      }
      // A dictation recording ends the meter at once, before this answer.
      const source = result.data;
      setState((state) =>
        state === "ended" && source !== "inUse" ? state : source,
      );
    });
    return () => {
      mounted = false;
      queueMeter(() => dictation.stopInputLevel());
    };
  });

  if (state === "ended" || state === "inUse" || state === "failed") {
    return (
      <div className="flex items-center justify-between gap-4">
        <p className="text-muted-foreground text-xs">
          {state === "inUse" ? (
            <Trans>Dictation is using the microphone.</Trans>
          ) : state === "failed" ? (
            <Trans>The microphone could not be opened.</Trans>
          ) : (
            <Trans>The microphone level stopped.</Trans>
          )}
        </p>
        <div className="flex shrink-0 gap-2">
          {state === "failed" && platform() === "macos" ? (
            <RestartAudioButton onRestarted={onRetry} />
          ) : null}
          <Button size="sm" variant="outline" onClick={onRetry}>
            <Trans>Check again</Trans>
          </Button>
        </div>
      </div>
    );
  }
  return (
    <div className="flex items-center gap-3">
      <span className="text-muted-foreground shrink-0 text-xs">
        <Trans>Input level</Trans>
      </span>
      <div
        role="meter"
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={Math.round(levelFraction(peak) * 100)}
        className={cn(["bg-muted h-1.5 flex-1 overflow-hidden rounded-full"])}
      >
        <div
          className={cn([
            "bg-primary h-full rounded-full",
            "transition-[width] duration-75",
          ])}
          style={{ width: `${levelFraction(peak) * 100}%` }}
        />
      </div>
    </div>
  );
}

/**
 * Restarts macOS's audio service for a microphone that will not open, as a
 * device switch can leave it; it asks for an administrator's password.
 */
function RestartAudioButton({ onRestarted }: { onRestarted: () => void }) {
  const restart = useMutation({
    mutationFn: restartMacAudio,
    onSuccess: (restarted) => {
      if (restarted) onRestarted();
    },
  });
  return (
    <Button
      size="sm"
      variant="outline"
      disabled={restart.isPending}
      onClick={() => restart.mutate()}
    >
      <Trans>Restart audio</Trans>
    </Button>
  );
}

/** A peak from 0 to 1 as a meter's fill, over the 60 dB below full scale. */
function levelFraction(peak: number) {
  if (peak <= 0) return 0;
  return Math.min(1, Math.max(0, (20 * Math.log10(peak) + 60) / 60));
}

/** The microphone dictation records from while a laptop's lid is closed. */
function ClamshellMicrophoneRow({ devices }: { devices: string[] }) {
  const { t } = useLingui();
  const value = useConfigValue("dictation_clamshell_microphone");
  const setValue = useSetSettingValue("dictation_clamshell_microphone");
  const options =
    value && !devices.includes(value) ? [value, ...devices] : devices;
  return (
    <SettingRow
      id="clamshell-microphone"
      title={<Trans>Microphone with the lid closed</Trans>}
      description={
        <Trans>
          When your laptop's lid is closed, as with an external display, dictate
          with this microphone instead of the one muffled under the lid.
        </Trans>
      }
    >
      {(labelProps) => (
        <Select
          value={value || CLAMSHELL_SAME}
          onValueChange={(next) =>
            setValue(next === CLAMSHELL_SAME ? "" : next)
          }
        >
          <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value={CLAMSHELL_SAME}>{t`Same as above`}</SelectItem>
            {options.map((device) => (
              <SelectItem key={device} value={device}>
                {device}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      )}
    </SettingRow>
  );
}

const CLAMSHELL_SAME = "__same__";
