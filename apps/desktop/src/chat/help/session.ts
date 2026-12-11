import { useCallback, useMemo } from "react";

import { useHelpModel } from "./model";
import {
  BUILTIN_DOCS_BUDGET,
  helpDocsContext,
  helpSystemPrompt,
  PROVIDER_DOCS_BUDGET,
} from "./prompt";
import { describeSettings } from "./settings";

import { useStoredSettingValues } from "~/settings/queries";
import { useConfigValue } from "~/shared/config";

/** What a help chat session runs with; the model is null until it can run. */
export function useHelpSession() {
  const help = useHelpModel();
  const stored = useStoredSettingValues();
  const language = useConfigValue("ai_language") || "en";
  const builtin = help.status === "ready" && help.builtin;
  const systemPrompt = useMemo(
    () =>
      helpSystemPrompt({ settings: describeSettings(stored.values), language }),
    [stored, language],
  );
  const questionContext = useCallback(
    (question: string) =>
      helpDocsContext(
        question,
        builtin ? BUILTIN_DOCS_BUDGET : PROVIDER_DOCS_BUDGET,
      ),
    [builtin],
  );
  return {
    help,
    model: help.status === "ready" ? help.model : undefined,
    systemPrompt,
    questionContext,
  };
}
