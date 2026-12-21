import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQuery } from "@tanstack/react-query";
import { platform } from "@tauri-apps/plugin-os";
import { type ReactNode, useId } from "react";

import { commands as annotate } from "@anlg/plugin-annotate";
import { commands as opener } from "@anlg/plugin-opener2";
import { commands as shortcutCommands } from "@anlg/plugin-shortcut";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";

import { DesktopShortcutsNote } from "./desktop-shortcuts";
import {
  ShortcutCapture,
  ShortcutCaptureHint,
  ShortcutKeys,
  shortcutKeys,
  useKeyLabel,
  useShortcutRecorder,
} from "./dictation-shortcut";

import { useAnnotateStatus } from "~/annotate/state";
import {
  annotateAvailable,
  annotateOnLinux,
  annotateTarget,
  openScreenRecordingSettings,
} from "~/annotate/system";
import { useCaptureShortcuts } from "~/capture/system";
import { useDictationPresetShortcut } from "~/dictation/presets";
import {
  useGivingWayShortcuts,
  useTakenDictationShortcuts,
} from "~/dictation/shortcut-modes";
import { localizeExternalMessage } from "~/i18n/external-messages";
import { SettingsPageTitle } from "~/settings/page-title";
import { setSettingValue, useSetSettingValue } from "~/settings/queries";
import type { SettingId } from "~/settings/search-index";
import { useConnections } from "~/settings/servers/api";
import {
  SETTING_CONTROL_CLASS,
  SettingRow,
  SettingSwitchRow,
} from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";

const RETENTIONS = ["week", "month", "forever"] as const;
const TARGETS = ["screen", "area", "window"] as const;
type Slot = "annotate" | "paste" | "pen";

const SLOT_KEYS = {
  annotate: "annotate_shortcut",
  paste: "annotate_paste_shortcut",
  pen: "annotate_pen_shortcut",
} as const;

function unwrap<T>(
  result: { status: "ok"; data: T } | { status: "error"; error: string },
): T {
  if (result.status === "error") throw new Error(result.error);
  return result.data;
}

export function SettingsAnnotate() {
  const { t } = useLingui();
  const enabled = useConfigValue("annotate_enabled");
  const setEnabled = useSetSettingValue("annotate_enabled");
  const retention = useConfigValue("annotate_retention");
  const setRetention = useSetSettingValue("annotate_retention");
  const target = annotateTarget(useConfigValue("annotate_target"));
  const setTarget = useSetSettingValue("annotate_target");
  const send = useConfigValue("annotate_send_to_server");
  const setSend = useSetSettingValue("annotate_send_to_server");
  const { data: connections = [] } = useConnections();
  const phase = useAnnotateStatus((state) => state.phase);
  const registrationError = useAnnotateStatus((state) => state.error);
  const available = annotateAvailable();
  const linux = annotateOnLinux();
  const reveal = useMutation({
    mutationFn: async () => {
      const dir = unwrap(await annotate.annotationsDir());
      unwrap(await opener.openPath(dir, null));
    },
  });

  if (!available) {
    return (
      <div className="flex flex-col gap-8">
        <SettingsPageTitle title={<Trans>Annotate</Trans>} />
        <p className="text-muted-foreground text-sm">
          <Trans>
            Annotate is available in the macOS and Linux apps downloaded from
            the website.
          </Trans>
        </p>
      </div>
    );
  }

  const retentionLabels = {
    week: t`Week`,
    month: t`Month`,
    forever: t`Forever`,
  };
  const targetLabels = {
    screen: t`Whole screen`,
    area: t`An area`,
    window: t`A window`,
  };

  return (
    <div className="flex flex-col gap-8">
      <SettingsPageTitle title={<Trans>Annotate</Trans>} />
      <div className="flex flex-col gap-6">
        <p className="text-muted-foreground text-sm">
          <Trans>
            Experimental. Record your screen while you draw on it in red and
            talk, then paste the result into a coding agent such as Claude Code:
            numbered key frames with your marks, and what you said at each one.
          </Trans>
        </p>
        <SettingSwitchRow
          id="enable-annotate"
          title={<Trans>Enable Annotate</Trans>}
          description={
            <Trans>
              Keep Librelog running to use the Annotate shortcuts in other apps.
            </Trans>
          }
          checked={enabled}
          onChange={setEnabled}
        />
        {enabled && <AnnotateShortcutSettings />}
        {enabled && registrationError && (
          <p role="alert" className="text-destructive text-sm">
            {registrationError}
          </p>
        )}
        {enabled && phase !== "idle" && (
          <p className="text-sm" role="status">
            {phase === "recording"
              ? t`Recording…`
              : phase === "starting"
                ? t`Starting…`
                : t`Finishing the annotation…`}
          </p>
        )}
        {linux ? (
          <>
            <p className="text-muted-foreground text-sm">
              <Trans>
                Your desktop asks which screen to share when you start an
                annotation, and remembers it where it can. The capsule and your
                red marks are part of the recording.
              </Trans>
            </p>
            <ForgetScreenChoice />
          </>
        ) : (
          <ScreenRecordingPermission />
        )}
        <SettingRow
          title={<Trans>Record</Trans>}
          description={
            target === "screen" ? (
              <Trans>The screen under the pointer.</Trans>
            ) : linux && target === "window" ? (
              <Trans>
                Your desktop asks which window to record each time. A window
                records without your red marks.
              </Trans>
            ) : (
              <Trans>
                Choose it on screen when you start: drag for an area, click a
                window, press Space to switch, Return for the whole screen. Only
                that part is recorded, and you draw only there.
              </Trans>
            )
          }
        >
          {(labelProps) => (
            <Select
              value={target}
              onValueChange={(next) => void setTarget(next)}
            >
              <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {TARGETS.map((option) => (
                  <SelectItem key={option} value={option}>
                    {targetLabels[option]}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          )}
        </SettingRow>
        <SettingRow
          title={<Trans>Keep annotations for</Trans>}
          description={
            retention === "forever" ? (
              <Trans>Nothing is deleted automatically.</Trans>
            ) : retention === "month" ? (
              <Trans>
                Video and audio are deleted after 30 days, the rest of each
                annotation after 90.
              </Trans>
            ) : (
              <Trans>
                Video and audio are deleted after 7 days, the rest of each
                annotation after 30.
              </Trans>
            )
          }
        >
          {(labelProps) => (
            <Select
              value={retention}
              onValueChange={(next) => void setRetention(next)}
            >
              <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {RETENTIONS.map((option) => (
                  <SelectItem key={option} value={option}>
                    {retentionLabels[option]}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          )}
        </SettingRow>
        {connections.length > 0 && (
          <SettingSwitchRow
            title={<Trans>Send annotations to your server</Trans>}
            description={
              <Trans>
                Each finished annotation goes to your space with its video,
                frames and narration, so the agents you allow read it from any
                computer or the cloud. You can also send one by one from the
                history.
              </Trans>
            }
            checked={send}
            onChange={setSend}
          />
        )}
        <div className="flex flex-wrap gap-2">
          <Button
            variant="outline"
            disabled={reveal.isPending}
            onClick={() => reveal.mutate()}
          >
            <Trans>Show annotations folder</Trans>
          </Button>
        </div>
        {reveal.isError && (
          <p role="alert" className="text-destructive text-sm">
            {localizeExternalMessage(reveal.error.message)}
          </p>
        )}
        <p className="text-muted-foreground text-xs">
          {linux ? (
            <Trans>
              A recording holds everything shown on the screen you share, what
              your microphone hears and your red marks. Each one is a folder on
              this computer, in Librelog's data folder under annotations, with
              the video, the audio, the key frames, a contact sheet and a
              summary. Your narration is transcribed by your transcription
              provider. Nothing else leaves this computer until you paste it
              somewhere, which sends it to that app and its provider, or send it
              to your server.
            </Trans>
          ) : (
            <Trans>
              A recording holds everything shown on the display under the
              pointer, what your microphone hears, your red marks, and the name
              and title of the app in front. Each one is a folder on this
              computer, in Librelog's data folder under annotations, with the
              video, the audio, the key frames, a contact sheet and a summary.
              Your narration is transcribed by your transcription provider.
              Nothing else leaves this computer until you paste it somewhere,
              which sends it to that app and its provider, or send it to your
              server.
            </Trans>
          )}
        </p>
      </div>
    </div>
  );
}

function AnnotateShortcutSettings() {
  const { t } = useLingui();
  const label = useKeyLabel();
  const hintId = useId();
  const shortcut = useConfigValue("annotate_shortcut");
  const paste = useConfigValue("annotate_paste_shortcut");
  const pen = useConfigValue("annotate_pen_shortcut");
  const dictation = useTakenDictationShortcuts();
  const pasteLastDictation = useConfigValue("dictation_paste_last_shortcut");
  const captureShortcuts = useCaptureShortcuts();
  const presetShortcut = useDictationPresetShortcut();
  const givingWay = useGivingWayShortcuts();
  const recorder = useShortcutRecorder<Slot>({
    validate: async (value, slot) => {
      const own = { annotate: shortcut, paste, pen };
      const taken = [
        ...dictation,
        pasteLastDictation,
        ...(Object.keys(own) as Slot[])
          .filter((other) => other !== slot)
          .map((other) => own[other]),
        ...captureShortcuts,
        ...(presetShortcut ? [presetShortcut] : []),
        ...givingWay,
      ];
      const result = await shortcutCommands.validateAnnotate(value, taken);
      return result.status === "error"
        ? localizeExternalMessage(result.error)
        : null;
    },
    persist: (value, slot) => setSettingValue(SLOT_KEYS[slot], value),
  });
  const rows: {
    slot: Slot;
    id: SettingId;
    value: string;
    title: ReactNode;
    description: ReactNode;
    captureLabel: string;
  }[] = [
    {
      slot: "annotate",
      id: "annotate-shortcut",
      value: shortcut,
      title: <Trans>Annotate shortcut</Trans>,
      description: annotateOnLinux() ? (
        <Trans>
          Press to start recording the screen you share, and again to finish.
          While recording, hold it to draw in red where the pointer goes, for up
          to 8 seconds at a time; let go, click or right click to stop drawing.
        </Trans>
      ) : (
        <Trans>
          Press to start recording the display under the pointer, and again to
          finish. While recording, hold it to draw in red where the pointer
          goes; let go to stop drawing. Escape turns drawing off.
        </Trans>
      ),
      captureLabel: t`New Annotate shortcut`,
    },
    {
      slot: "paste",
      id: "annotate-paste-shortcut",
      value: paste,
      title: <Trans>Paste last annotation shortcut</Trans>,
      description: (
        <Trans>
          Pastes the contact sheet's file path, then the summary, into the
          focused app. In Claude Code and similar terminal agents, the path
          attaches the image.
        </Trans>
      ),
      captureLabel: t`New Paste last annotation shortcut`,
    },
    {
      slot: "pen",
      id: "annotate-pen-shortcut",
      value: pen,
      title: <Trans>Pen shortcut</Trans>,
      description: annotateOnLinux() ? (
        <Trans>
          While recording, press it to turn drawing on or off, as the capsule's
          pen does. It is held only while recording, so it types as usual the
          rest of the time. It isn't available on Wayland, where your desktop
          would keep those keys for good.
        </Trans>
      ) : (
        <Trans>
          While recording, press it to turn drawing on or off, as the capsule's
          pen does; scrolling still reaches the app under the pointer. It is
          held only while recording, so it types as usual the rest of the time.
        </Trans>
      ),
      captureLabel: t`New Pen shortcut`,
    },
  ];

  return (
    <div className="flex flex-col gap-3">
      {rows.map((row) => {
        const parts = shortcutKeys(row.value);
        const keys = parts.map(label).join(" ");
        return (
          <SettingRow
            key={row.slot}
            id={row.id}
            title={row.title}
            description={row.description}
            controlWidth="content"
          >
            {() =>
              recorder.editing === row.slot ? (
                <ShortcutCapture
                  label={row.captureLabel}
                  doubleTap={false}
                  describedBy={hintId}
                  busy={recorder.saving}
                  onInput={recorder.input}
                  onConfirm={(value) => recorder.save(value, row.slot)}
                  onCancel={recorder.finish}
                />
              ) : (
                <Button
                  type="button"
                  variant="outline"
                  aria-label={t`Change shortcut ${keys}`}
                  disabled={recorder.saving || recorder.editing !== null}
                  data-shortcut-record
                  onClick={() => recorder.start(row.slot)}
                >
                  <ShortcutKeys keys={parts} />
                </Button>
              )
            }
          </SettingRow>
        );
      })}
      {platform() === "linux" && (
        <p className="text-muted-foreground text-xs">
          <Trans>
            On Wayland, your desktop asks you to approve each new shortcut and
            may let you choose other keys; Librelog shows the keys it uses.
            Control + Alt + period turns drawing off, and holding the shortcut
            draws only where the desktop reports when you let go.
          </Trans>
        </p>
      )}
      <DesktopShortcutsNote shortcuts={[shortcut, paste]} />
      {recorder.editing !== null && (
        <ShortcutCaptureHint id={hintId} doubleTap={false} />
      )}
      {recorder.error && (
        <p role="alert" className="text-destructive text-sm">
          {recorder.error.message}
        </p>
      )}
    </div>
  );
}

/** Linux: the sharing dialog remembers the screen; this asks again. */
function ForgetScreenChoice() {
  const forget = useMutation({
    mutationFn: async () => unwrap(await annotate.forgetScreenChoice()),
  });
  return (
    <SettingRow
      title={<Trans>Screen to record</Trans>}
      description={
        forget.isError ? (
          localizeExternalMessage(forget.error.message)
        ) : forget.isSuccess ? (
          <Trans>The next recording asks which screen to record.</Trans>
        ) : (
          <Trans>Your desktop remembers the screen you picked last.</Trans>
        )
      }
      controlWidth="content"
    >
      {() => (
        <Button
          variant="outline"
          disabled={forget.isPending}
          onClick={() => forget.mutate()}
        >
          <Trans>Ask which screen to record again</Trans>
        </Button>
      )}
    </SettingRow>
  );
}

function ScreenRecordingPermission() {
  const { t } = useLingui();
  // Probed only on this page: the check can fall back to a capture that
  // macOS may answer with its prompt.
  const access = useQuery({
    queryKey: ["annotate-screen-recording"],
    queryFn: async () => unwrap(await annotate.screenRecording()),
    refetchOnWindowFocus: true,
  });
  const open = useMutation({ mutationFn: openScreenRecordingSettings });
  const labels: Record<string, string> = {
    granted: t`Allowed`,
    denied: t`Not allowed`,
    not_determined: t`Not asked yet. macOS asks the first time you annotate.`,
    needs_restart: t`Allowed. Quit and reopen Librelog to use it.`,
  };

  return (
    <SettingRow
      title={<Trans>Screen Recording</Trans>}
      description={
        access.data
          ? (labels[access.data] ?? access.data)
          : access.isError
            ? localizeExternalMessage(access.error.message)
            : t`Checking…`
      }
      controlWidth="content"
    >
      {() => (
        <Button
          variant="outline"
          disabled={open.isPending}
          onClick={() => open.mutate()}
        >
          <Trans>Open System Settings</Trans>
        </Button>
      )}
    </SettingRow>
  );
}
