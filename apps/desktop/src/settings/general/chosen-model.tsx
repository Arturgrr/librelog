import { useLingui } from "@lingui/react/macro";
import type { ReactNode } from "react";

import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectLabel,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";

import { useChosenLanguageModel } from "~/ai/hooks";
import { useConfiguredLlmModels } from "~/settings/ai/llm/configured-models";
import { displayLlmModelId } from "~/settings/ai/shared/model-display";
import { useSetSettingValues } from "~/settings/queries";
import { SETTING_CONTROL_CLASS, SettingRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";

/**
 * A model chosen for one feature that sends what is on the screen, among the
 * providers set up in Intelligence. It never falls back to another model, and
 * says so when the one chosen runs in the cloud.
 */
export function ChosenModelSetting({
  providerKey,
  modelKey,
  title,
  description,
  cloud,
  missing,
  offer = () => true,
}: {
  providerKey:
    | "meeting_screen_descriptions_provider"
    | "screen_memory_recap_provider";
  modelKey: "meeting_screen_descriptions_model" | "screen_memory_recap_model";
  title: ReactNode;
  description: ReactNode;
  /** What a cloud model is sent. */
  cloud: ReactNode;
  /** What happens until a model is chosen. */
  missing: ReactNode;
  offer?: (provider: string, model: string) => boolean;
}) {
  const { t } = useLingui();
  const provider = useConfigValue(providerKey);
  const model = useConfigValue(modelKey);
  const setValues = useSetSettingValues();
  const chosen = useChosenLanguageModel({ provider, model });
  const groups = useConfiguredLlmModels({ provider, model }).flatMap(
    (group) => {
      const shown = group.shown.filter(
        (id) =>
          offer(group.provider.id, id) ||
          (group.provider.id === provider && id === model),
      );
      return shown.length > 0 ? [{ ...group, shown }] : [];
    },
  );

  return (
    <div className="flex flex-col gap-2">
      <SettingRow title={title} description={description}>
        {(labelProps) => (
          <Select
            value={provider && model ? JSON.stringify([provider, model]) : ""}
            onValueChange={(value) => {
              const [nextProvider, nextModel] = JSON.parse(value) as [
                string,
                string,
              ];
              setValues({
                [providerKey]: nextProvider,
                [modelKey]: nextModel,
              });
            }}
          >
            <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
              <SelectValue placeholder={t`Choose a model`} />
            </SelectTrigger>
            <SelectContent>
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
      {chosen ? (
        !chosen.local && (
          <p className="text-xs text-amber-600" role="status">
            {cloud}
          </p>
        )
      ) : (
        <p className="text-muted-foreground text-xs" role="status">
          {missing}
        </p>
      )}
    </div>
  );
}
