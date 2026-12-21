import { Trans, useLingui } from "@lingui/react/macro";

import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";

import { sttProviderGroup } from "./catalog";

import { useSetSettingValues } from "~/settings/queries";
import {
  SETTING_CONTROL_CLASS,
  SettingRow,
  SettingSwitchRow,
} from "~/settings/setting-row";
import { useConfigValues } from "~/shared/config";
import {
  targetKey,
  useTranscriptionTargets,
} from "~/stt/transcription-targets";

const NONE = "none";

/**
 * How transcription runs beyond the model: the model a failed transcription
 * is tried again with, and how long an on-device model stays loaded.
 */
export function SttRunOptions({
  current,
}: {
  current: { provider: string; model: string } | null;
}) {
  const { t } = useLingui();
  const setValues = useSetSettingValues();
  const {
    stt_fallback_provider,
    stt_fallback_model,
    local_model_unload,
    local_model_prewarm,
    local_stt_speed_test,
  } = useConfigValues([
    "stt_fallback_provider",
    "stt_fallback_model",
    "local_model_unload",
    "local_model_prewarm",
    "local_stt_speed_test",
  ] as const);
  const { models } = useTranscriptionTargets();
  const fallbacks = models.filter(
    (model) =>
      model.provider !== current?.provider || model.model !== current.model,
  );
  const fallback =
    stt_fallback_provider && stt_fallback_model
      ? targetKey({
          provider: stt_fallback_provider,
          model: stt_fallback_model,
        })
      : NONE;
  const onDevice = current && sttProviderGroup(current.provider) === "local";

  return (
    <div className="flex flex-col gap-4">
      <SettingRow
        title={<Trans>Fallback model</Trans>}
        description={
          <Trans>
            When a transcription fails, Librelog tries it again with this model
            and tells you.
          </Trans>
        }
      >
        {(labelProps) => (
          <Select
            value={fallback}
            onValueChange={(value) => {
              const target = fallbacks.find(
                (model) => targetKey(model) === value,
              );
              setValues({
                stt_fallback_provider: target?.provider ?? "",
                stt_fallback_model: target?.model ?? "",
              });
            }}
          >
            <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
              <SelectValue placeholder={t`None`} />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value={NONE}>
                <Trans>None</Trans>
              </SelectItem>
              {fallback !== NONE &&
              !fallbacks.some((model) => targetKey(model) === fallback) ? (
                <SelectItem value={fallback}>{stt_fallback_model}</SelectItem>
              ) : null}
              {fallbacks.map((model) => (
                <SelectItem key={targetKey(model)} value={targetKey(model)}>
                  {model.label}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        )}
      </SettingRow>
      {onDevice ? (
        <>
          <SettingRow
            title={<Trans>Unload the model</Trans>}
            description={
              <Trans>
                Keeping it loaded makes the next transcription start sooner but
                holds on to memory.
              </Trans>
            }
          >
            {(labelProps) => (
              <Select
                value={local_model_unload}
                onValueChange={(value) =>
                  setValues({ local_model_unload: value })
                }
              >
                <SelectTrigger
                  {...labelProps}
                  className={SETTING_CONTROL_CLASS}
                >
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value="immediately">
                    <Trans>Right after each use</Trans>
                  </SelectItem>
                  <SelectItem value="1m">
                    <Trans>After 1 minute idle</Trans>
                  </SelectItem>
                  <SelectItem value="5m">
                    <Trans>After 5 minutes idle</Trans>
                  </SelectItem>
                  <SelectItem value="15m">
                    <Trans>After 15 minutes idle</Trans>
                  </SelectItem>
                  <SelectItem value="60m">
                    <Trans>After 1 hour idle</Trans>
                  </SelectItem>
                  <SelectItem value="never">
                    <Trans>Never</Trans>
                  </SelectItem>
                </SelectContent>
              </Select>
            )}
          </SettingRow>
          <SettingSwitchRow
            title={<Trans>Load the model when Librelog opens</Trans>}
            description={
              <Trans>
                So the first dictation or meeting does not wait for it.
              </Trans>
            }
            checked={local_model_prewarm}
            onChange={(checked) => setValues({ local_model_prewarm: checked })}
          />
          <SettingSwitchRow
            title={<Trans>Speed test</Trans>}
            description={
              <Trans>
                Experimental. Times the downloaded models on your latest
                dictation and suggests the one that keeps up on this computer.
              </Trans>
            }
            checked={local_stt_speed_test}
            onChange={(checked) => setValues({ local_stt_speed_test: checked })}
          />
        </>
      ) : null}
    </div>
  );
}
