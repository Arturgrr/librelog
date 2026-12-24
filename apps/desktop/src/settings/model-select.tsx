import { Trans, useLingui } from "@lingui/react/macro";
import type { ReactNode } from "react";

import { Button } from "@anlg/ui/components/ui/button";
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectLabel,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";

import {
  LLM_FEATURE_KEYS,
  LLM_SELECTION_KEYS,
  llmSelection,
} from "~/ai/llm-features";
import { useConfiguredLlmModels } from "~/settings/ai/llm/configured-models";
import { displayLlmModelId } from "~/settings/ai/shared/model-display";
import { displayModelLabel } from "~/settings/ai/stt/shared";
import { openSettingsPage } from "~/settings/links";
import { useSetSettingValues } from "~/settings/queries";
import { SETTING_CONTROL_CLASS, SettingRow } from "~/settings/setting-row";
import { useConfigValues } from "~/shared/config";
import {
  STT_FEATURE_KEYS,
  STT_SELECTION_KEYS,
  type SttFeature,
  sttSelection,
} from "~/stt/features";
import { useTranscriptionTargets } from "~/stt/transcription-targets";

// Radix Select can't hold an empty value.
const FOLLOW = "follow";
const NONE = "";

function MoreModels({ page }: { page: "transcription" | "intelligence" }) {
  return (
    <Button
      variant="link"
      className="h-auto self-end p-0 text-xs"
      onClick={() => openSettingsPage(page)}
    >
      {page === "transcription" ? (
        <Trans>Models and providers in Transcription</Trans>
      ) : (
        <Trans>Models and providers in Intelligence</Trans>
      )}
    </Button>
  );
}

/** The transcription model of one feature, among the ones ready to use. */
export function TranscriptionModelSetting({
  feature,
  description,
  linked = true,
}: {
  feature: SttFeature;
  description?: ReactNode;
  /** Ends with the link to the models' page; the first setup has no pages. */
  linked?: boolean;
}) {
  const { t } = useLingui();
  const values = useConfigValues(STT_SELECTION_KEYS);
  const setValues = useSetSettingValues();
  const { models } = useTranscriptionTargets();
  const { provider, model, own } = sttSelection(feature, values);
  const chosen =
    own && provider && model ? JSON.stringify([provider, model]) : null;
  const options = models.map((target) => ({
    value: JSON.stringify([target.provider, target.model]),
    label: target.label,
  }));
  if (chosen && model && !options.some(({ value }) => value === chosen))
    options.unshift({ value: chosen, label: displayModelLabel(model) });

  return (
    <div className="flex flex-col gap-1">
      <SettingRow
        title={<Trans>Transcription model</Trans>}
        description={description}
      >
        {(labelProps) => (
          <Select
            value={chosen ?? (feature === "notes" ? NONE : FOLLOW)}
            onValueChange={(value) => {
              const [nextProvider, nextModel] =
                value === FOLLOW
                  ? ["", ""]
                  : (JSON.parse(value) as [string, string]);
              setValues({
                [STT_FEATURE_KEYS[feature].provider]: nextProvider,
                [STT_FEATURE_KEYS[feature].model]: nextModel,
              });
            }}
          >
            <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
              <SelectValue placeholder={t`Choose a model`} />
            </SelectTrigger>
            <SelectContent>
              {feature === "notes" ? null : (
                <SelectItem value={FOLLOW}>{t`Same as notes`}</SelectItem>
              )}
              {options.map((option) => (
                <SelectItem key={option.value} value={option.value}>
                  {option.label}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        )}
      </SettingRow>
      {linked ? <MoreModels page="transcription" /> : null}
    </div>
  );
}

/** The AI model of the notes or of the assistant, among the providers set up. */
export function WritingModelSetting({
  feature,
  title,
  description,
}: {
  feature: "notes" | "assistant";
  title: ReactNode;
  description?: ReactNode;
}) {
  const { t } = useLingui();
  const { provider, model, own } = llmSelection(
    feature,
    useConfigValues(LLM_SELECTION_KEYS),
  );
  const setValues = useSetSettingValues();
  const chosen =
    own && provider && model ? JSON.stringify([provider, model]) : null;
  const groups = useConfiguredLlmModels({
    provider: provider ?? "",
    model: model ?? "",
  });
  // The chosen one shows even while its provider isn't connected.
  const missing =
    chosen !== null &&
    !groups.some(
      (group) => group.provider.id === provider && group.shown.includes(model!),
    );

  return (
    <div className="flex flex-col gap-1">
      <SettingRow title={title} description={description}>
        {(labelProps) => (
          <Select
            value={chosen ?? (feature === "notes" ? NONE : FOLLOW)}
            onValueChange={(value) => {
              const [nextProvider, nextModel] =
                value === FOLLOW
                  ? ["", ""]
                  : (JSON.parse(value) as [string, string]);
              setValues({
                [LLM_FEATURE_KEYS[feature].provider]: nextProvider,
                [LLM_FEATURE_KEYS[feature].model]: nextModel,
                // A level kept from another model could be one it refuses.
                ...(feature === "notes"
                  ? { current_llm_reasoning_effort: "default" as const }
                  : {}),
              });
            }}
          >
            <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
              <SelectValue placeholder={t`Choose a model`} />
            </SelectTrigger>
            <SelectContent>
              {feature === "notes" ? null : (
                <SelectItem value={FOLLOW}>{t`Same as summaries`}</SelectItem>
              )}
              {missing ? (
                <SelectItem value={chosen}>
                  {displayLlmModelId(model!)}
                </SelectItem>
              ) : null}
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
      <MoreModels page="intelligence" />
    </div>
  );
}
