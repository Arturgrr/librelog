import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { commands as transcription } from "@anlg/plugin-transcription";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";

import { useSetSettingValue } from "~/settings/queries";
import {
  SETTING_CONTROL_CLASS,
  SettingRow,
  SettingSwitchRow,
} from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";
import { useListener } from "~/stt/contexts";

const MODES = ["muffled", "quiet", "muted", "robot"] as const;

/**
 * The voice filter for calls while you dictate: "Librelog Microphone" passes
 * your microphone to call apps and filters it during a dictation. Off by
 * default. macOS needs a driver for it, installed only from here.
 */
export function DictationVoiceFilterSettings() {
  const { t } = useLingui();
  const enabled = useConfigValue("voice_filter_enabled");
  const setEnabled = useSetSettingValue("voice_filter_enabled");
  const saved = useConfigValue("voice_filter_mode");
  const setMode = useSetSettingValue("voice_filter_mode");
  const mode = MODES.find((option) => option === saved) ?? "muffled";
  const microphone = useConfigValue("microphone_device");
  const preview = useMutation({
    mutationFn: async () => {
      const result = await transcription.previewVoiceFilter(
        mode,
        microphone || null,
      );
      if (result.status === "error") throw new Error(result.error);
    },
  });
  const label = (option: (typeof MODES)[number]) =>
    ({
      muffled: t`Muffled`,
      quiet: t`Quiet`,
      muted: t`Muted`,
      robot: t`Robot`,
    })[option];

  return (
    <>
      <SettingSwitchRow
        id="voice-filter"
        title={<Trans>Voice filter for calls (experimental)</Trans>}
        description={
          <Trans>
            Changes what people in a call hear of you while you dictate. Choose
            Librelog Microphone as the microphone in your call app: it sounds
            like your own until you dictate.
          </Trans>
        }
        checked={enabled}
        onChange={setEnabled}
      />
      {enabled && <VirtualMicrophoneSetting />}
      {enabled && (
        <SettingRow
          id="voice-filter-mode"
          title={<Trans>Filter</Trans>}
          description={
            preview.isPending ? (
              <Trans>Speak for three seconds, then listen.</Trans>
            ) : preview.isError ? (
              preview.error.message
            ) : (
              <Trans>Preview records a few seconds and plays them back.</Trans>
            )
          }
          controlWidth="content"
        >
          {(labelProps) => (
            <div className="flex gap-2">
              <Select value={mode} onValueChange={(value) => setMode(value)}>
                <SelectTrigger
                  {...labelProps}
                  className={`${SETTING_CONTROL_CLASS} w-32`}
                >
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {MODES.map((option) => (
                    <SelectItem key={option} value={option}>
                      {label(option)}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
              <Button
                type="button"
                size="sm"
                variant="outline"
                disabled={preview.isPending}
                onClick={() => preview.mutate()}
              >
                <Trans>Preview</Trans>
              </Button>
            </div>
          )}
        </SettingRow>
      )}
    </>
  );
}

const STATUS_QUERY_KEY = ["virtual-microphone-status"] as const;

function VirtualMicrophoneSetting() {
  const queryClient = useQueryClient();
  const recording = useListener(
    (state) => state.live.status !== "inactive" || state.live.loading,
  );
  const { data: status } = useQuery({
    queryKey: STATUS_QUERY_KEY,
    queryFn: async () => {
      const result = await transcription.virtualMicrophoneStatus();
      if (result.status === "error") throw new Error(result.error);
      return result.data;
    },
    refetchInterval: 2_000,
  });
  const change = useMutation({
    mutationFn: async (install: boolean) => {
      const result = install
        ? await transcription.installVirtualMicrophone()
        : await transcription.uninstallVirtualMicrophone();
      if (result.status === "error") throw new Error(result.error);
    },
    onSettled: () =>
      queryClient.invalidateQueries({ queryKey: STATUS_QUERY_KEY }),
  });
  if (!status) return null;

  const { driver } = status;
  const installed = driver === "installed" || driver === "outdated";
  return (
    <SettingRow
      id="virtual-microphone"
      title={<Trans>Librelog Microphone</Trans>}
      description={
        !status.supported ? (
          <Trans>
            Not available on Windows, which only takes virtual microphones from
            signed drivers. You can still preview the filters.
          </Trans>
        ) : change.isError ? (
          change.error.message
        ) : status.problem ? (
          status.problem
        ) : driver === "unavailable" ? (
          <Trans>This build of Librelog doesn't include the driver.</Trans>
        ) : driver === "notInstalled" ? (
          <Trans>
            Your Mac needs a driver for it. macOS asks for an administrator, and
            sound stops for a moment.
          </Trans>
        ) : driver === "outdated" ? (
          <Trans>
            A new version of the driver is ready. macOS asks for an
            administrator, and sound stops for a moment.
          </Trans>
        ) : status.inUse ? (
          <Trans>An app is using it now.</Trans>
        ) : (
          <Trans>
            Ready to choose in your call app. Your real microphone only opens
            while an app uses it.
          </Trans>
        )
      }
      controlWidth="content"
    >
      {(labelProps) => (
        <div {...labelProps} role="group" className="flex gap-2">
          {(driver === "notInstalled" || driver === "outdated") && (
            <Button
              type="button"
              size="sm"
              variant="outline"
              // Core Audio restarts, which would cut a recording.
              disabled={change.isPending || recording}
              onClick={() => change.mutate(true)}
            >
              {driver === "outdated" ? (
                <Trans>Update driver</Trans>
              ) : (
                <Trans>Install driver</Trans>
              )}
            </Button>
          )}
          {installed && (
            <Button
              type="button"
              size="sm"
              variant="outline"
              disabled={change.isPending || recording}
              onClick={() => change.mutate(false)}
            >
              <Trans>Remove driver</Trans>
            </Button>
          )}
        </div>
      )}
    </SettingRow>
  );
}
