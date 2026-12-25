import { Trans, useLingui } from "@lingui/react/macro";

import { Button } from "@anlg/ui/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";

import { sttProviderGroup } from "./catalog";
import { useSttSettings } from "./context";
import { formatLanguageList } from "./language-support";
import { rankModelsForLanguages } from "./on-device-recommendation";
import { formatModelSize } from "./shared";

import { useNotifications } from "~/contexts/notifications";
import { InlineNotice } from "~/settings/ai/shared/in-use-bar";
import { useSetSettingValues } from "~/settings/queries";
import {
  SETTING_CONTROL_CLASS,
  SettingRow,
  SettingSwitchRow,
} from "~/settings/setting-row";
import { useConfigValue, useConfigValues } from "~/shared/config";
import { useLocalModelsForLanguages } from "~/stt/auto-model";
import {
  targetKey,
  useTranscriptionTargets,
} from "~/stt/transcription-targets";

const NONE = "none";

function AutoModelSetting() {
  const { i18n } = useLingui();
  const setValues = useSetSettingValues();
  const checked = useConfigValue("stt_auto_model_per_language");
  const { languages, cpu, models } = useLocalModelsForLanguages();
  const { startDownload, queuedDownloads } = useSttSettings();
  const { activeDownloads } = useNotifications();
  const { recommended } = rankModelsForLanguages(models, languages, { cpu });
  const best = models.find(({ id }) => id === recommended);
  const isDownloading =
    !!best &&
    (queuedDownloads.includes(best.id) ||
      activeDownloads.some(({ model }) => model === best.id));
  const size = formatModelSize(best?.sizeBytes);

  return (
    <div className="flex flex-col gap-2">
      <SettingSwitchRow
        id="auto-model-per-language"
        title={<Trans>Best model for each language</Trans>}
        description={
          <Trans>
            Switches to the most accurate downloaded model for the languages you
            speak, before you record or dictate. Choosing a model yourself turns
            this off.
          </Trans>
        }
        checked={checked}
        onChange={(value) => setValues({ stt_auto_model_per_language: value })}
      />
      {checked && best && !best.isDownloaded && !isDownloading ? (
        <InlineNotice
          action={
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={() => startDownload(best.id, "gguf")}
            >
              {size ? (
                <Trans>Download · {size}</Trans>
              ) : (
                <Trans>Download</Trans>
              )}
            </Button>
          }
        >
          <Trans>
            {best.displayName} is the best one for{" "}
            {formatLanguageList(languages, i18n)}, but it isn't downloaded.
          </Trans>
        </InlineNotice>
      ) : null}
    </div>
  );
}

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
      {current?.provider === "gguf" ? <AutoModelSetting /> : null}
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
