import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { open as selectVideo } from "@tauri-apps/plugin-dialog";

import { commands as annotate } from "@anlg/plugin-annotate";
import { commands as opener } from "@anlg/plugin-opener2";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";
import { cn } from "@anlg/utils";

import { TranscriptionModelSetting } from "./model-select";
import { SettingsPage, SettingsSection } from "./page";
import { ScreenRecordingPermission } from "./screen-recording";

import { annotateVideo } from "~/annotate/lifecycle";
import { useAnnotateStatus } from "~/annotate/state";
import {
  annotateAvailable,
  annotateInkColor,
  annotateOnLinux,
  annotateOnMac,
  annotateTarget,
  annotateVideoExtensions,
  INK_COLORS,
  type InkColor,
} from "~/annotate/system";
import { captureAvailable } from "~/capture/system";
import { localizeExternalMessage } from "~/i18n/external-messages";
import { useSetSettingValue } from "~/settings/queries";
import {
  ManagedNote,
  SETTING_CONTROL_CLASS,
  SettingRow,
  SettingSwitchRow,
} from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";
import { isManaged } from "~/shared/managed-policy";
import { ShortcutGroup } from "~/shortcuts/group";

const RETENTIONS = ["week", "month", "forever"] as const;
const TARGETS = ["screen", "area", "window"] as const;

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
  const clicks = useConfigValue("annotate_clicks");
  const setClicks = useSetSettingValue("annotate_clicks");
  const pointing = useConfigValue("annotate_pointing");
  const setPointing = useSetSettingValue("annotate_pointing");
  const card = useConfigValue("capture_show_card");
  const setCard = useSetSettingValue("capture_show_card");
  const phase = useAnnotateStatus((state) => state.phase);
  const registrationError = useAnnotateStatus((state) => state.error);
  const available = annotateAvailable();
  const linux = annotateOnLinux();
  const mac = annotateOnMac();
  const reveal = useMutation({
    mutationFn: async () => {
      const dir = unwrap(await annotate.annotationsDir());
      unwrap(await opener.openPath(dir, null));
    },
  });

  const pickVideo = useMutation({
    mutationFn: async () => {
      const path = await selectVideo({
        multiple: false,
        filters: [{ name: t`Videos`, extensions: annotateVideoExtensions() }],
      });
      if (typeof path === "string") await annotateVideo({ path, clicks: [] });
    },
  });

  if (isManaged("annotate")) {
    return (
      <SettingsPage title={<Trans>Show</Trans>}>
        <ManagedNote />
      </SettingsPage>
    );
  }

  if (!available) {
    return (
      <SettingsPage title={<Trans>Show</Trans>}>
        <p className="text-muted-foreground text-sm">
          <Trans>
            Show is available in the apps downloaded from the website.
          </Trans>
        </p>
      </SettingsPage>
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
    <SettingsPage
      title={<Trans>Show</Trans>}
      lead={
        <Trans>
          Experimental. Record your screen while you draw on it, click, point
          and talk, then paste the result into a coding agent such as Claude
          Code: numbered key frames with your marks and clicks, and what you
          said at each one.
        </Trans>
      }
    >
      <div className="flex flex-col gap-6">
        <SettingSwitchRow
          id="enable-annotate"
          title={<Trans>Enable Show</Trans>}
          description={
            <Trans>
              Keep Librelog running to use the Show shortcuts in other apps.
            </Trans>
          }
          checked={enabled}
          onChange={setEnabled}
        />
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
                marks are part of the recording.
              </Trans>
            </p>
            <ForgetScreenChoice />
          </>
        ) : mac ? (
          <ScreenRecordingPermission
            notAsked={t`Not asked yet. macOS asks the first time you use Show.`}
          />
        ) : null}
        <TranscriptionModelSetting
          feature="annotate"
          description={
            <Trans>
              Writes down what you say while you show something. It can be
              different from the one for notes.
            </Trans>
          }
        />
      </div>
      <ShortcutGroup group="annotate" />
      <SettingsSection title={<Trans>Recording</Trans>}>
        <SettingRow
          title={<Trans>Record</Trans>}
          description={
            target === "screen" ? (
              <Trans>The screen under the pointer.</Trans>
            ) : linux && target === "window" ? (
              <Trans>
                Your desktop asks which window to record each time. A window
                records without your marks.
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
        <InkColorSetting />
        <SettingSwitchRow
          id="annotate-clicks"
          title={<Trans>Mark clicks</Trans>}
          description={
            linux ? (
              <Trans>
                Each click gets a numbered blue ring and its own key frame. On
                Wayland your desktop doesn't tell Librelog where you click, so
                they aren't marked there.
              </Trans>
            ) : !mac ? (
              <Trans>
                Each click gets a numbered blue ring and its own key frame.
              </Trans>
            ) : (
              <Trans>
                Each click gets a numbered blue ring, its own key frame and the
                name of the button or link you clicked. Names need the
                Accessibility permission; what you type is never read.
              </Trans>
            )
          }
          checked={clicks}
          onChange={setClicks}
        />
        <SettingSwitchRow
          id="annotate-pointing"
          title={<Trans>Hold Control to point</Trans>}
          description={
            linux ? (
              <Trans>
                While recording, hold Control by itself to point at something
                without drawing on it. Shortcuts with Control keep working. Not
                available on Wayland.
              </Trans>
            ) : (
              <Trans>
                While recording, hold Control by itself to point at something
                without drawing on it: a halo follows the pointer, and clicks
                still reach the app. Shortcuts with Control keep working.
              </Trans>
            )
          }
          checked={pointing}
          onChange={setPointing}
        />
        {captureAvailable() && (
          <SettingSwitchRow
            title={<Trans>Show a card</Trans>}
            description={
              <Trans>
                In the corner of the screen when an annotation is ready. During
                a meeting its pin attaches it to the note. The same switch as in
                Captures.
              </Trans>
            }
            checked={card}
            onChange={setCard}
          />
        )}
      </SettingsSection>
      <SettingsSection title={<Trans>Keeping</Trans>}>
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
        <div className="flex flex-wrap gap-2">
          <Button
            variant="outline"
            disabled={reveal.isPending}
            onClick={() => reveal.mutate()}
          >
            <Trans>Show annotations folder</Trans>
          </Button>
          {enabled && (
            <Button
              variant="outline"
              disabled={pickVideo.isPending || phase !== "idle"}
              onClick={() => pickVideo.mutate()}
            >
              <Trans>Make an annotation from a video…</Trans>
            </Button>
          )}
        </div>
        {enabled && (
          <p className="text-muted-foreground text-xs">
            <Trans>
              A ready video, such as a screen recording someone sent you,
              becomes key frames and a transcript in the same way. The video
              itself isn't changed. Agents connected through MCP can also ask
              you to record something: you get a notification, and nothing
              records until you start it.
            </Trans>
          </p>
        )}
        {reveal.isError && (
          <p role="alert" className="text-destructive text-sm">
            {localizeExternalMessage(reveal.error.message)}
          </p>
        )}
        <p className="text-muted-foreground text-xs">
          {linux ? (
            <Trans>
              A recording holds everything shown on the screen you share, what
              your microphone hears, your marks and where you click and point.
              Each one is a folder on this computer, in Librelog's data folder
              under annotations, with the video, the audio, the key frames, a
              contact sheet and a summary. Your narration is transcribed by your
              transcription provider. Nothing else leaves this computer until
              you paste it somewhere: then it goes to that app and its provider.
            </Trans>
          ) : !mac ? (
            <Trans>
              A recording holds everything shown on the display under the
              pointer, what your microphone hears, your marks, where you click
              and point, and the name and title of the app in front. Each one is
              a folder on this computer, in Librelog's data folder under
              annotations, with the video, the audio, the key frames, a contact
              sheet and a summary. Your narration is transcribed by your
              transcription provider. Nothing else leaves this computer until
              you paste it somewhere: then it goes to that app and its provider.
            </Trans>
          ) : (
            <Trans>
              A recording holds everything shown on the display under the
              pointer, what your microphone hears, your marks, where you click
              and point with the names of those buttons and links, and the name
              and title of the app in front. Each one is a folder on this
              computer, in Librelog's data folder under annotations, with the
              video, the audio, the key frames, a contact sheet and a summary.
              Your narration is transcribed by your transcription provider.
              Nothing else leaves this computer until you paste it somewhere:
              then it goes to that app and its provider.
            </Trans>
          )}
        </p>
      </SettingsSection>
    </SettingsPage>
  );
}

function InkColorSetting() {
  const { t } = useLingui();
  const color = annotateInkColor(useConfigValue("annotate_ink_color"));
  const setColor = useSetSettingValue("annotate_ink_color");
  const names: Record<InkColor, string> = {
    "#ff3b30": t`Red`,
    "#ff9500": t`Orange`,
    "#ffd60a": t`Yellow`,
    "#34c759": t`Green`,
    "#bf5af2": t`Purple`,
    "#ffffff": t`White`,
  };
  return (
    <SettingRow
      id="annotate-ink-color"
      title={<Trans>Ink color</Trans>}
      description={
        <Trans>What you draw with. Clicks and pointing are always blue.</Trans>
      }
      controlWidth="content"
    >
      {(labelProps) => (
        <div {...labelProps} role="radiogroup" className="flex gap-2">
          {INK_COLORS.map((option) => (
            <button
              key={option}
              type="button"
              role="radio"
              aria-checked={option === color}
              aria-label={names[option]}
              title={names[option]}
              onClick={() => void setColor(option)}
              className={cn([
                "size-6 cursor-pointer rounded-full",
                "shadow-[inset_0_0_0_1px_rgb(0_0_0/0.16)]",
                "focus-visible:outline-ring focus-visible:outline-2",
                option === color &&
                  "ring-foreground ring-offset-background ring-2 ring-offset-2",
              ])}
              style={{ background: option }}
            />
          ))}
        </div>
      )}
    </SettingRow>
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
