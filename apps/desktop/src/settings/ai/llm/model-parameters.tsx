import { Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";

import { Button } from "@anlg/ui/components/ui/button";
import { Input } from "@anlg/ui/components/ui/input";
import { cn } from "@anlg/utils";

import {
  getModelParameters,
  MODEL_PARAMETER_LIMITS,
  type ModelParameterKey,
  type ModelParameters,
  parseModelParameterValue,
  withModelParameters,
} from "~/ai/model-parameters";
import { useSetSettingValue } from "~/settings/queries";
import { useConfigValue } from "~/shared/config";

const KEYS = Object.keys(MODEL_PARAMETER_LIMITS) as ModelParameterKey[];

/** Temperature, top-p and limits the summaries use with this model. */
export function ModelParametersControl({
  providerId,
  modelId,
}: {
  providerId: string;
  modelId: string;
}) {
  const stored = useConfigValue("llm_model_parameters");
  const setStored = useSetSettingValue("llm_model_parameters");
  const choice = { provider: providerId, model: modelId };
  const current = getModelParameters({ llm_model_parameters: stored }, choice);

  return (
    <details className="group border-border border-t pt-4">
      <summary className="text-muted-foreground hover:text-foreground w-fit cursor-pointer text-xs">
        <Trans>Advanced</Trans>
      </summary>
      <ModelParametersForm
        key={`${providerId}:${modelId}:${JSON.stringify(current)}`}
        current={current}
        onSave={(parameters) =>
          setStored(withModelParameters(stored, choice, parameters))
        }
      />
    </details>
  );
}

function ModelParametersForm({
  current,
  onSave,
}: {
  current: ModelParameters;
  onSave: (parameters: ModelParameters) => void;
}) {
  const { t } = useLingui();
  const labels: Record<ModelParameterKey, string> = {
    temperature: t`Temperature`,
    topP: t`Top-p`,
    maxTokens: t`Max tokens`,
    contextWindow: t`Context window`,
  };
  const hints: Record<ModelParameterKey, string> = {
    temperature: t`0 to 2. Lower is more focused.`,
    topP: t`0 to 1.`,
    maxTokens: t`Longest summary, in tokens.`,
    contextWindow: t`Tokens the model reads at once. Longer meetings are summarized in parts.`,
  };
  const form = useForm({
    defaultValues: Object.fromEntries(
      KEYS.map((key) => [key, current[key]?.toString() ?? ""]),
    ) as Record<ModelParameterKey, string>,
    onSubmit: ({ value }) => {
      onSave(
        Object.fromEntries(
          KEYS.map((key) => [key, parseModelParameterValue(key, value[key])]),
        ),
      );
    },
  });

  return (
    <form
      className="mt-3 flex flex-col gap-3"
      onSubmit={(event) => {
        event.preventDefault();
        event.stopPropagation();
        void form.handleSubmit();
      }}
    >
      <p className="text-faint text-xs">
        <Trans>
          Used for summaries with this model. Leave a field empty for the
          provider's default.
        </Trans>
      </p>
      <div className="grid grid-cols-2 gap-3">
        {KEYS.map((key) => (
          <form.Field
            key={key}
            name={key}
            validators={{
              onChange: ({ value }) =>
                value.trim() &&
                parseModelParameterValue(key, value) === undefined
                  ? t`Not a valid value`
                  : undefined,
            }}
          >
            {(field) => (
              <label className="flex flex-col gap-1">
                <span className="text-xs font-medium">{labels[key]}</span>
                <Input
                  name={key}
                  inputMode="decimal"
                  value={field.state.value}
                  placeholder={t`Default`}
                  aria-invalid={field.state.meta.errors.length > 0}
                  onChange={(event) => field.handleChange(event.target.value)}
                  className="h-8 text-xs"
                />
                <span
                  className={cn([
                    "text-xs",
                    field.state.meta.errors.length > 0
                      ? "text-danger"
                      : "text-faint",
                  ])}
                >
                  {field.state.meta.errors[0] ?? hints[key]}
                </span>
              </label>
            )}
          </form.Field>
        ))}
      </div>
      <form.Subscribe selector={(state) => [state.canSubmit, state.isDirty]}>
        {([canSubmit, isDirty]) => (
          <div className="flex gap-2">
            <Button
              type="submit"
              size="sm"
              variant="outline"
              disabled={!canSubmit || !isDirty}
            >
              <Trans>Save</Trans>
            </Button>
            <Button
              type="button"
              size="sm"
              variant="ghost"
              onClick={() => onSave({})}
            >
              <Trans>Reset to defaults</Trans>
            </Button>
          </div>
        )}
      </form.Subscribe>
    </form>
  );
}
