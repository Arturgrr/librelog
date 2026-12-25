import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQuery } from "@tanstack/react-query";
import { downloadDir, homeDir } from "@tauri-apps/api/path";
import { open as selectFolder } from "@tauri-apps/plugin-dialog";
import type { ReactNode } from "react";

import { commands as capture } from "@anlg/plugin-capture";
import { FolderSimple } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";

import { ReplaceSystemShortcuts } from "./capture-shortcuts";
import { displayPath } from "./general/storage/path-utils";
import { ScreenRecordingPermission } from "./screen-recording";

import { unwrap } from "~/capture/lifecycle";
import { useCaptureStatus } from "~/capture/state";
import { captureAvailable, captureOnLinux } from "~/capture/system";
import { useSystemShortcuts } from "~/capture/system-shortcuts";
import { localizeExternalMessage } from "~/i18n/external-messages";
import { screenHistoryAvailable } from "~/screen-history/system";
import { SettingsPage, SettingsSection } from "~/settings/page";
import { setSettingValue, useSetSettingValue } from "~/settings/queries";
import { ReplaySettings } from "~/settings/replay";
import type { SettingKey } from "~/settings/schema";
import { ScreenMemorySettings } from "~/settings/screen-memory";
import type { SettingId } from "~/settings/search-index";
import {
  SETTING_CONTROL_CLASS,
  SettingRow,
  SettingSwitchRow,
} from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";
import { usePermission } from "~/shared/hooks/usePermissions";
import { ShortcutGroup } from "~/shortcuts/group";
import { useTabs } from "~/store/zustand/tabs";

const CAPTURE_SHORTCUTS = [
  "capture_shortcut_area",
  "capture_shortcut_fullscreen",
  "capture_shortcut_window",
  "capture_shortcut_record",
  "capture_shortcut_gif",
  "capture_draw_shortcut",
] as const;

export function SettingsCapture() {
  const { t } = useLingui();
  const openNew = useTabs((state) => state.openNew);
  const available = captureAvailable();
  const history = screenHistoryAvailable();
  return (
    <SettingsPage
      title={<Trans>Captures</Trans>}
      sections={[
        {
          id: "general",
          label: t`General`,
          content: available ? (
            <GeneralCaptureSettings
              onOpenCaptures={() => openNew({ type: "captures" })}
            />
          ) : (
            <p className="text-muted-foreground text-sm">
              <Trans>
                Screenshots and screen recordings are available in the macOS and
                Linux apps downloaded from the website.
              </Trans>
            </p>
          ),
        },
        ...(available
          ? [
              {
                id: "images",
                label: t`Images`,
                content: (
                  <SettingsSection title={<Trans>Screenshots</Trans>}>
                    <ScreenshotSettings />
                  </SettingsSection>
                ),
              },
              {
                id: "recordings",
                label: t`Recordings`,
                content: (
                  <SettingsSection title={<Trans>Recordings</Trans>}>
                    <RecordingSettings />
                  </SettingsSection>
                ),
              },
            ]
          : []),
        ...(history
          ? [
              {
                id: "replay",
                label: t`Replay`,
                content: <ReplaySettings />,
              },
              {
                id: "memory",
                label: t`Screen memory`,
                content: <ScreenMemorySettings />,
              },
            ]
          : []),
      ]}
    />
  );
}

function GeneralCaptureSettings({
  onOpenCaptures,
}: {
  onOpenCaptures: () => void;
}) {
  const { t } = useLingui();
  const enabled = useConfigValue("capture_enabled");
  const registrationError = useCaptureStatus((state) => state.error);
  const system = useSystemShortcuts();

  return (
    <>
      <div className="flex flex-col gap-6">
        <SettingSwitchRow
          id="enable-screenshots"
          title={<Trans>Enable screenshots and recordings</Trans>}
          description={
            system.replaced ? (
              <Trans>
                Take screenshots, record the screen as a movie or a GIF, and
                mark them up, with shortcuts that work in any app. Turning this
                off gives macOS its screenshot shortcuts back: turn it off
                before uninstalling Librelog.
              </Trans>
            ) : (
              <Trans>
                Take screenshots, record the screen as a movie or a GIF, and
                mark them up, with shortcuts that work in any app.
              </Trans>
            )
          }
          checked={enabled}
          disabled={system.pending}
          onChange={(on) =>
            on
              ? void setSettingValue("capture_enabled", true)
              : system.disableCapture()
          }
        />
        {enabled && registrationError && (
          <p role="alert" className="text-destructive text-sm">
            {registrationError}
          </p>
        )}
        {captureOnLinux() ? (
          <p className="text-muted-foreground text-sm">
            <Trans>
              Your desktop asks before Librelog takes a screenshot or records
              the screen, in its own dialog.
            </Trans>
          </p>
        ) : (
          <ScreenRecordingPermission
            notAsked={t`Not asked yet. macOS asks the first time you capture.`}
          />
        )}
      </div>
      {enabled && (
        <>
          <ShortcutGroup group="capture" keys={CAPTURE_SHORTCUTS} />
          <ReplaceSystemShortcuts />
          <AfterCapturing />
        </>
      )}
      <div className="flex flex-col items-start gap-3">
        <Button variant="outline" onClick={onOpenCaptures}>
          <Trans>Open captures</Trans>
        </Button>
        <p className="text-muted-foreground text-xs">
          {captureOnLinux() ? (
            <Trans>
              Captures stay on your computer, in the folder you choose or in
              Librelog's data folder. Nothing leaves it until you paste or share
              a capture: then it goes wherever you paste it.
            </Trans>
          ) : (
            <Trans>
              Captures stay on this Mac, in the folder you choose or in
              Librelog's data folder. Nothing leaves it until you paste or share
              a capture: then it goes wherever you paste it.
            </Trans>
          )}
        </p>
      </div>
    </>
  );
}

function Switch({
  id,
  setting,
  title,
  description,
}: {
  id?: SettingId;
  setting: Extract<
    SettingKey,
    | "capture_copy_to_clipboard"
    | "capture_save_to_folder"
    | "capture_show_card"
    | "capture_open_editor"
    | "capture_close_after_copy"
    | "capture_show_cursor"
    | "capture_record_cursor"
    | "capture_record_microphone"
    | "capture_record_system_audio"
    | "capture_record_camera"
    | "capture_record_keys"
    | "capture_adjust_area"
  >;
  title: ReactNode;
  description?: ReactNode;
}) {
  const checked = useConfigValue(setting);
  const set = useSetSettingValue(setting);
  return (
    <SettingSwitchRow
      id={id}
      title={title}
      description={description}
      checked={checked}
      onChange={set}
    />
  );
}

function Choice<K extends SettingKey>({
  setting,
  title,
  description,
  options,
}: {
  setting: K;
  title: ReactNode;
  description?: ReactNode;
  options: { value: string; label: string }[];
}) {
  const value = useConfigValue(setting);
  const numeric = typeof value === "number";
  return (
    <SettingRow title={title} description={description}>
      {(labelProps) => (
        <Select
          value={String(value)}
          onValueChange={(next) =>
            void setSettingValue(
              setting,
              (numeric ? Number(next) : next) as never,
            ).catch((error) =>
              console.error(`[settings] failed to update ${setting}`, error),
            )
          }
        >
          <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {options.map((option) => (
              <SelectItem key={option.value} value={option.value}>
                {option.label}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      )}
    </SettingRow>
  );
}

function AfterCapturing() {
  const saveToFolder = useConfigValue("capture_save_to_folder");
  return (
    <SettingsSection title={<Trans>After capturing</Trans>}>
      <Switch
        setting="capture_copy_to_clipboard"
        title={<Trans>Copy to the clipboard</Trans>}
      />
      <Switch
        setting="capture_save_to_folder"
        title={<Trans>Save to a folder</Trans>}
        description={
          <Trans>
            When this is off, captures are kept in Librelog's data folder. They
            are listed in Captures either way.
          </Trans>
        }
      />
      {saveToFolder && <CaptureFolderRow />}
      <Switch
        setting="capture_show_card"
        title={<Trans>Show a card</Trans>}
        description={
          captureOnLinux() ? (
            <Trans>
              A preview in the corner of the screen to copy, save or edit the
              capture.
            </Trans>
          ) : (
            <Trans>
              A preview in the corner of the screen to copy, save or edit the
              capture, or drag it into another app.
            </Trans>
          )
        }
      />
      <Switch
        setting="capture_open_editor"
        title={<Trans>Open the editor right away</Trans>}
        description={<Trans>For screenshots.</Trans>}
      />
      <Switch
        id="capture-close-after-copy"
        setting="capture_close_after_copy"
        title={<Trans>Close the editor after copying</Trans>}
        description={
          <Trans>
            Its card goes too. What you changed is kept as a new capture.
          </Trans>
        }
      />
    </SettingsSection>
  );
}

function useCaptureFolder() {
  const folder = useConfigValue("capture_folder");
  const downloads = useQuery({
    queryKey: ["download-dir"],
    queryFn: downloadDir,
  });
  return { folder, path: folder || downloads.data };
}

function CaptureFolderRow() {
  const { t } = useLingui();
  const { folder, path } = useCaptureFolder();
  const { data: home } = useQuery({ queryKey: ["home-dir"], queryFn: homeDir });
  const change = useMutation({
    mutationFn: async (action: "choose" | "reset") => {
      if (action === "reset") return setSettingValue("capture_folder", "");
      const selected = await selectFolder({
        title: t`Choose a folder for captures`,
        directory: true,
        multiple: false,
        defaultPath: path,
      });
      if (selected && selected !== path) {
        await setSettingValue("capture_folder", selected);
      }
    },
  });

  return (
    <div className="flex flex-col gap-1">
      <div className="flex w-full min-w-0 items-center justify-between gap-4">
        <div className="flex min-w-0 flex-1 items-center gap-2">
          <FolderSimple className="text-muted-foreground size-4 shrink-0" />
          <div className="min-w-0">
            <h3 className="text-sm font-medium">
              {folder ? <Trans>Folder</Trans> : <Trans>Downloads</Trans>}
            </h3>
            <p className="text-muted-foreground truncate text-xs" title={path}>
              {displayPath(path, home)}
            </p>
          </div>
        </div>
        <div className="flex shrink-0 items-center gap-2">
          {folder && (
            <Button
              variant="ghost"
              disabled={change.isPending}
              onClick={() => change.mutate("reset")}
            >
              <Trans>Use Downloads</Trans>
            </Button>
          )}
          <Button
            variant="outline"
            disabled={change.isPending}
            onClick={() => change.mutate("choose")}
          >
            <Trans>Choose…</Trans>
          </Button>
        </div>
      </div>
      {change.isError && (
        <p role="alert" className="text-destructive text-xs">
          {localizeExternalMessage(change.error.message)}
        </p>
      )}
    </div>
  );
}

function ScreenshotSettings() {
  return (
    <>
      <Choice
        setting="capture_image_format"
        title={<Trans>Format</Trans>}
        description={
          <Trans>PNG keeps every pixel; JPEG makes smaller files.</Trans>
        }
        options={[
          { value: "png", label: "PNG" },
          { value: "jpeg", label: "JPEG" },
        ]}
      />
      {!captureOnLinux() && (
        <>
          <Switch
            setting="capture_adjust_area"
            title={<Trans>Adjust the area before capturing</Trans>}
            description={
              <Trans>
                Move it, resize it or type its size, then press Return. When
                this is off, letting go of the mouse takes the screenshot.
              </Trans>
            }
          />
          <Switch
            setting="capture_show_cursor"
            title={<Trans>Include the pointer</Trans>}
          />
        </>
      )}
    </>
  );
}

function RecordingSettings() {
  const { t } = useLingui();
  return (
    <>
      <Choice
        setting="capture_record_fps"
        title={<Trans>Frame rate</Trans>}
        options={[
          { value: "30", label: t`30 fps` },
          { value: "60", label: t`60 fps` },
        ]}
      />
      <Choice
        setting="capture_record_scale"
        title={<Trans>Scale</Trans>}
        description={<Trans>Of the screen's pixels the movie keeps.</Trans>}
        options={[
          { value: "1", label: t`Full` },
          { value: "0.75", label: "75%" },
          { value: "0.5", label: "50%" },
        ]}
      />
      <Choice
        setting="capture_record_max_height"
        title={<Trans>Resolution</Trans>}
        description={<Trans>At most; smaller screens keep their size.</Trans>}
        options={[
          { value: "0", label: t`The screen's own` },
          { value: "2160", label: "2160p (4K)" },
          { value: "1440", label: "1440p" },
          { value: "1080", label: "1080p" },
          { value: "720", label: "720p" },
        ]}
      />
      {captureOnLinux() ? null : (
        <Choice
          setting="capture_record_codec"
          title={<Trans>Video format</Trans>}
          description={
            <Trans>
              HEVC makes smaller files at the same quality, but some players and
              sites cannot open it.
            </Trans>
          }
          options={[
            { value: "h264", label: "H.264" },
            { value: "hevc", label: "HEVC (H.265)" },
          ]}
        />
      )}
      <Switch
        setting="capture_record_cursor"
        title={<Trans>Show the pointer</Trans>}
      />
      {captureOnLinux() ? (
        <>
          <p className="text-muted-foreground -mt-2 text-xs">
            <Trans>
              To stop a recording, press its shortcut again, choose Record
              Screen in Librelog's menu in the top bar, or stop sharing from
              your desktop's screen-sharing indicator. Recordings have no sound
              yet.
            </Trans>
          </p>
          <ForgetScreenChoice />
        </>
      ) : (
        <>
          <Choice
            setting="capture_record_countdown"
            title={<Trans>Countdown</Trans>}
            description={<Trans>Before the recording starts.</Trans>}
            options={[
              { value: "0", label: t`Off` },
              { value: "3", label: t`3 seconds` },
              { value: "5", label: t`5 seconds` },
              { value: "10", label: t`10 seconds` },
            ]}
          />
          <Switch
            setting="capture_record_microphone"
            title={<Trans>Record the microphone</Trans>}
          />
          <Switch
            setting="capture_record_system_audio"
            title={<Trans>Record system audio</Trans>}
          />
          <Switch
            setting="capture_record_camera"
            title={<Trans>Show the camera</Trans>}
            description={
              <Trans>
                Your camera's picture in a bubble over the recording. Drag it
                anywhere, click it to change its size, and double-click it to
                change its shape. The video editor can still move or hide it.
              </Trans>
            }
          />
          <Switch
            id="capture-record-keys"
            setting="capture_record_keys"
            title={<Trans>Keep the shortcuts I use</Trans>}
            description={
              <Trans>
                To show them in the video editor. Only shortcuts such as ⌘C and
                keys such as F5 and the arrows, never what you type, and nothing
                in password fields.
              </Trans>
            }
          />
          <KeysPermission />
          <p className="text-muted-foreground -mt-2 text-xs">
            <Trans>
              The bar that opens with a recording has these switches too, and
              keeps them as you leave them. GIFs have no sound.
            </Trans>
          </p>
        </>
      )}
      <Choice
        setting="capture_gif_fps"
        title={<Trans>GIF frame rate</Trans>}
        description={
          <Trans>Long GIFs use a lower frame rate to stay small.</Trans>
        }
        options={[
          { value: "10", label: t`10 fps` },
          { value: "15", label: t`15 fps` },
          { value: "20", label: t`20 fps` },
        ]}
      />
      <Choice
        setting="capture_gif_max_width"
        title={<Trans>GIF width</Trans>}
        description={<Trans>At most; smaller areas keep their size.</Trans>}
        options={[
          { value: "480", label: t`480 pixels` },
          { value: "720", label: t`720 pixels` },
          { value: "1080", label: t`1080 pixels` },
        ]}
      />
    </>
  );
}

/** Shortcuts used in other apps are only seen with Accessibility. */
function KeysPermission() {
  const on = useConfigValue("capture_record_keys");
  return on ? <AccessibilityNeeded /> : null;
}

function AccessibilityNeeded() {
  const accessibility = usePermission("accessibility");
  if (
    accessibility.status === undefined ||
    accessibility.status === "authorized"
  )
    return null;
  return (
    <div className="-mt-2 flex items-center justify-between gap-4">
      <p className="text-muted-foreground text-xs">
        <Trans>
          Allow Librelog under Accessibility in System Settings to keep them.
        </Trans>
      </p>
      <Button
        variant="outline"
        size="sm"
        onClick={() =>
          // macOS lists an app there only once it has asked.
          accessibility.status === "neverRequested"
            ? accessibility.request()
            : void accessibility.open()
        }
      >
        {accessibility.status === "neverRequested" ? (
          <Trans>Allow</Trans>
        ) : (
          <Trans>Open System Settings</Trans>
        )}
      </Button>
    </div>
  );
}

/** Linux: the sharing dialog remembers the screen; this asks again. */
function ForgetScreenChoice() {
  const forget = useMutation({
    mutationFn: async () => unwrap(await capture.forgetScreenChoice()),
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
