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
import type { SettingId } from "~/settings/search-index";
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
                ...(nextProvider === "gguf"
                  ? { stt_auto_model_per_language: false }
                  : {}),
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

function parseChoice(value: string) {
  return JSON.parse(value) as [string, string];
}

/** One AI model among the providers set up, or the `unset` option. */
function LlmModelRow({
  id,
  title,
  description,
  provider,
  model,
  unset,
  onChange,
}: {
  id?: SettingId;
  title: ReactNode;
  description?: ReactNode;
  provider: string | undefined;
  model: string | undefined;
  /** What no choice reads as; left out when a model must be chosen. */
  unset?: string;
  onChange: (provider: string, model: string) => void;
}) {
  const { t } = useLingui();
  const chosen = provider && model ? JSON.stringify([provider, model]) : null;
  const groups = useConfiguredLlmModels({ provider, model });
  // The chosen one shows even while its provider isn't connected.
  const missing =
    chosen !== null &&
    !groups.some(
      (group) => group.provider.id === provider && group.shown.includes(model!),
    );

  return (
    <SettingRow id={id} title={title} description={description}>
      {(labelProps) => (
        <Select
          value={chosen ?? (unset === undefined ? NONE : FOLLOW)}
          onValueChange={(value) => {
            if (value === FOLLOW) onChange("", "");
            else onChange(...parseChoice(value));
          }}
        >
          <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
            <SelectValue placeholder={t`Choose a model`} />
          </SelectTrigger>
          <SelectContent>
            {unset === undefined ? null : (
              <SelectItem value={FOLLOW}>{unset}</SelectItem>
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

  return (
    <div className="flex flex-col gap-1">
      <LlmModelRow
        title={title}
        description={description}
        provider={own ? provider : undefined}
        model={own ? model : undefined}
        unset={feature === "notes" ? undefined : t`Same as summaries`}
        onChange={(nextProvider, nextModel) =>
          setValues({
            [LLM_FEATURE_KEYS[feature].provider]: nextProvider,
            [LLM_FEATURE_KEYS[feature].model]: nextModel,
            // A level kept from another model could be one it refuses.
            ...(feature === "notes"
              ? { current_llm_reasoning_effort: "default" as const }
              : {}),
          })
        }
      />
      <MoreModels page="intelligence" />
    </div>
  );
}

/** The model a failed summary or title is written with instead. */
export function SummaryFallbackSetting({ id }: { id?: SettingId }) {
  const { t } = useLingui();
  const { summary_fallback_provider, summary_fallback_model } = useConfigValues(
    ["summary_fallback_provider", "summary_fallback_model"] as const,
  );
  const setValues = useSetSettingValues();

  return (
    <LlmModelRow
      id={id}
      title={<Trans>Fallback summary model</Trans>}
      description={
        <Trans>
          When the summary model fails, this one writes the summary and the
          title, and the note says so.
        </Trans>
      }
      provider={summary_fallback_provider || undefined}
      model={summary_fallback_model || undefined}
      unset={t`None`}
      onChange={(provider, model) =>
        setValues({
          summary_fallback_provider: provider,
          summary_fallback_model: model,
        })
      }
    />
  );
}
