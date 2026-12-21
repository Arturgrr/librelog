import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { save } from "@tauri-apps/plugin-dialog";

import { commands as dictation } from "@anlg/plugin-dictation";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";
import { toast } from "@anlg/ui/components/ui/toast";

import {
  DICTATION_AUDIO_MAX_GB,
  DICTATION_AUDIO_RETENTIONS,
  normalizeAudioRetention,
} from "./store";

import { useSetSettingValue } from "~/settings/queries";
import { SETTING_CONTROL_CLASS, SettingRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";

/**
 * How long kept dictation audio stays apart from its text, how much of it
 * may pile up, and a ZIP of all of it.
 */
export function DictationAudioLimits() {
  const { t } = useLingui();
  const retention = normalizeAudioRetention(
    useConfigValue("dictation_audio_retention"),
  );
  const setRetention = useSetSettingValue("dictation_audio_retention");
  const stored = useConfigValue("dictation_audio_max_gb");
  const max = DICTATION_AUDIO_MAX_GB.find((gb) => gb === stored) ?? 0;
  const setMax = useSetSettingValue("dictation_audio_max_gb");
  const labels = {
    history: t`As long as the dictation`,
    day: t`1 day`,
    week: t`1 week`,
    month: t`30 days`,
  };
  const exportZip = useMutation({
    mutationFn: async () => {
      const path = await save({
        defaultPath: "librelog-dictation-audio.zip",
        filters: [{ name: "ZIP", extensions: ["zip"] }],
      });
      if (!path) return null;
      const result = await dictation.exportHistoryAudio(path);
      if (result.status === "error") throw new Error(result.error);
      return result.data;
    },
    onSuccess: (count) => {
      if (count !== null) toast.success(t`Saved ${count} recordings.`);
    },
    onError: (error) => toast.error(error.message),
  });

  return (
    <div className="border-border flex flex-col gap-4 border-l-2 pl-4">
      <SettingRow
        id="dictation-audio-retention"
        title={<Trans>Keep audio for</Trans>}
        description={
          <Trans>
            Deletes the recordings sooner than their text. Pinned dictations
            keep theirs.
          </Trans>
        }
      >
        {(labelProps) => (
          <Select value={retention} onValueChange={setRetention}>
            <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {DICTATION_AUDIO_RETENTIONS.map((option) => (
                <SelectItem key={option} value={option}>
                  {labels[option]}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        )}
      </SettingRow>
      <SettingRow
        id="dictation-audio-max-size"
        title={<Trans>Most audio kept</Trans>}
        description={
          <Trans>
            Past this size, the oldest recordings are deleted first. Their text
            stays.
          </Trans>
        }
      >
        {(labelProps) => (
          <Select
            value={String(max)}
            onValueChange={(value) => setMax(Number(value))}
          >
            <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {DICTATION_AUDIO_MAX_GB.map((gb) => (
                <SelectItem key={gb} value={String(gb)}>
                  {gb === 0 ? t`No limit` : t`${gb} GB`}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        )}
      </SettingRow>
      <div>
        <Button
          variant="outline"
          size="sm"
          disabled={exportZip.isPending}
          onClick={() => exportZip.mutate()}
        >
          <Trans>Export audio as ZIP</Trans>
        </Button>
      </div>
    </div>
  );
}
