import { Trans, useLingui } from "@lingui/react/macro";

import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectLabel,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";

import { acceptsAudio, isAudioDictationProvider } from "~/dictation/multimodal";
import { useConfiguredLlmModels } from "~/settings/ai/llm/configured-models";
import { displayLlmModelId } from "~/settings/ai/shared/model-display";
import { useSetSettingValues } from "~/settings/queries";
import { SETTING_CONTROL_CLASS, SettingRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";

// Radix Select can't hold an empty value, so "off" has its own.
const OFF = "off";

/** Experimental: an audio model that transcribes and cleans in one call. */
export function DictationAudioModel() {
  const { t } = useLingui();
  const provider = useConfigValue("dictation_audio_model_provider");
  const model = useConfigValue("dictation_audio_model");
  const setValues = useSetSettingValues();
  const chosen = provider && model ? JSON.stringify([provider, model]) : null;
  const groups = useConfiguredLlmModels({ provider, model })
    .filter((group) => isAudioDictationProvider(group.provider.id))
    .map((group) => ({
      ...group,
      shown: group.shown.filter(
        (id) =>
          acceptsAudio(group.provider.id, id) ||
          (group.provider.id === provider && id === model),
      ),
    }))
    .filter((group) => group.shown.length > 0);

  return (
    <SettingRow
      id="audio-model-dictation"
      title={<Trans>Transcribe and clean in one step</Trans>}
      description={
        <Trans>
          Experimental. An audio model from Gemini or OpenAI hears the recording
          and writes the cleaned text in one call, instead of speech-to-text
          followed by cleanup. If it fails or takes longer than 20 seconds, the
          dictation goes through speech-to-text as usual. Voice memos and edits
          by voice always use speech-to-text.
        </Trans>
      }
    >
      {(labelProps) => (
        <Select
          value={chosen ?? OFF}
          onValueChange={(value) => {
            const [nextProvider, nextModel] =
              value === OFF
                ? ["", ""]
                : (JSON.parse(value) as [string, string]);
            setValues({
              dictation_audio_model_provider: nextProvider,
              dictation_audio_model: nextModel,
            });
          }}
        >
          <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value={OFF}>{t`Off`}</SelectItem>
            {groups.map((group) => (
              <SelectGroup key={group.provider.id}>
                <SelectLabel>{group.label}</SelectLabel>
                {group.shown.map((id) => (
                  <SelectItem
                    key={id}
                    value={JSON.stringify([group.provider.id, id])}
                  >
                    {displayLlmModelId(id)}
                  </SelectItem>
                ))}
              </SelectGroup>
            ))}
          </SelectContent>
        </Select>
      )}
    </SettingRow>
  );
}
