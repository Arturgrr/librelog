import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";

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

const MODES = ["muffled", "quiet", "muted", "robot"] as const;

/**
 * The voice filter for calls while you dictate. Experimental and off by
 * default: the filtered "Librelog Microphone" for call apps does not exist
 * yet, so for now it only lets you hear each mode.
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
            Changes what people in a call hear of you while you dictate. Only
            the preview works for now: call apps cannot use the filtered
            microphone yet.
          </Trans>
        }
        checked={enabled}
        onChange={setEnabled}
      />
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
