import { t } from "@lingui/core/macro";
import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { useState } from "react";

import type { RefineOutcome } from "@anlg/plugin-dictation";
import {
  ArrowsClockwise,
  Check,
  CircleNotch,
  Copy,
} from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";

import { diffWords } from "./diff";
import { DiffText } from "./diff-text";
import { type DictationEntry, replaceDictationFinalText } from "./store";

import { useDictationCleanupModel } from "~/ai/hooks/useLLMConnection";
import {
  cleanupPromptName,
  useCleanupPrompts,
} from "~/dictation/cleanup-prompts";
import { rankStoredDictationKeywords } from "~/dictation/learning";
import {
  refineOutcome,
  rewriteFailedNotice,
  useCleanupPreferences,
  useSpokenRules,
} from "~/dictation/refine";
import { useConfigValue, useDictionaryEntries } from "~/shared/config";

/** The texts of an entry that can be compared, newest first. */
function comparableTexts(
  entry: DictationEntry,
  labels: {
    transcript: string;
    final: string;
    version: (index: number) => string;
  },
) {
  return [
    { id: "final", label: labels.final, text: entry.finalText },
    { id: "transcript", label: labels.transcript, text: entry.rawText },
    ...entry.versions.map((version, index) => ({
      id: `version-${index}`,
      label: labels.version(index + 1),
      text: version.finalText,
    })),
  ].filter((option) => option.text);
}

/** Two texts of a dictation side by side, with what changed between them marked. */
export function CompareVersions({ entry }: { entry: DictationEntry }) {
  const { t } = useLingui();
  const options = comparableTexts(entry, {
    transcript: t`Transcript`,
    final: t`Final text`,
    version: (number) => t`Earlier version ${number}`,
  });
  const [fromId, setFromId] = useState("transcript");
  const [toId, setToId] = useState("final");
  const from = options.find((option) => option.id === fromId) ?? options[1];
  const to = options.find((option) => option.id === toId) ?? options[0];
  if (!from || !to || options.length < 2) return null;

  const pick = (
    value: string,
    onChange: (id: string) => void,
    label: string,
  ) => (
    <Select value={value} onValueChange={onChange}>
      <SelectTrigger className="h-7 w-44 max-w-full" aria-label={label}>
        <SelectValue />
      </SelectTrigger>
      <SelectContent>
        {options.map((option) => (
          <SelectItem key={option.id} value={option.id}>
            {option.label}
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  );

  return (
    <div className="flex flex-col gap-2">
      <div className="flex flex-wrap items-center gap-2 text-xs">
        <h4 className="font-medium">
          <Trans>Compare</Trans>
        </h4>
        {pick(from.id, setFromId, t`Compare from`)}
        <span className="text-muted-foreground">
          <Trans>with</Trans>
        </span>
        {pick(to.id, setToId, t`Compare with`)}
      </div>
      <DiffText parts={diffWords(from.text, to.text)} />
    </div>
  );
}

const CLEANUP = "cleanup";

/**
 * Runs the transcript through cleanup again, with the person's current
 * instructions, Dictionary and model, or one of their cleanup prompts, and
 * shows what it would change against the final text; the result can be copied
 * or kept, the old final text becoming a version.
 */
export function CleanUpAgain({ entry }: { entry: DictationEntry }) {
  const { t } = useLingui();
  const model = useDictationCleanupModel();
  const spoken = useSpokenRules();
  const preferences = useCleanupPreferences();
  const replacements = useConfigValue(
    "personalization_dictionary_replacements",
  );
  const vocabulary = useDictionaryEntries();
  const prompts = useCleanupPrompts().filter((prompt) => prompt.prompt.trim());
  const [promptId, setPromptId] = useState(CLEANUP);
  const prompt = prompts.find((entry) => entry.id === promptId) ?? null;

  const run = useMutation({
    mutationFn: async () => {
      let modelError: unknown = null;
      const outcome = await refineOutcome({
        operationId: crypto.randomUUID(),
        text: entry.rawText,
        terms: await rankStoredDictationKeywords("text"),
        options: {
          cleanup: true,
          voiceEdit: false,
          context: false,
          replacements: replacements || [],
          vocabulary,
          spoken,
          ...preferences,
          prompt: prompt?.prompt ?? null,
        },
        field: null,
        models: { cleanup: model, edit: null },
        signal: new AbortController().signal,
        onModelError: (error) => {
          modelError = error;
        },
      });
      return cleanedText(outcome, modelError, preferences.deadlineMs / 1_000);
    },
  });
  const copy = useMutation({ mutationFn: (text: string) => writeText(text) });
  const keep = useMutation({
    mutationFn: (text: string) => replaceDictationFinalText(entry.id, text),
  });
  const result = run.data;

  return (
    <div className="flex flex-col gap-2">
      <div className="flex flex-wrap items-center gap-2">
        {prompts.length > 0 && (
          <Select
            value={prompt ? prompt.id : CLEANUP}
            onValueChange={setPromptId}
            disabled={run.isPending}
          >
            <SelectTrigger
              className="h-7 w-48 max-w-full"
              aria-label={t`Process with`}
            >
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value={CLEANUP}>
                <Trans>Cleanup</Trans>
              </SelectItem>
              {prompts.map((prompt) => (
                <SelectItem key={prompt.id} value={prompt.id}>
                  {cleanupPromptName(prompt)}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        )}
        <Button
          variant="outline"
          size="sm"
          disabled={run.isPending || !entry.rawText.trim()}
          onClick={() => {
            keep.reset();
            copy.reset();
            run.mutate();
          }}
        >
          {run.isPending ? (
            <CircleNotch className="size-3.5 animate-spin" aria-hidden="true" />
          ) : (
            <ArrowsClockwise className="size-3.5" aria-hidden="true" />
          )}
          {prompt ? (
            <Trans>Rewrite again</Trans>
          ) : (
            <Trans>Clean up again</Trans>
          )}
        </Button>
      </div>
      {run.isError && (
        <p role="alert" className="text-destructive text-xs">
          {run.error.message}
        </p>
      )}
      {result && (
        <div className="flex flex-col gap-2">
          {result.note && (
            <p role="alert" className="text-destructive text-xs">
              {result.note}
            </p>
          )}
          <DiffText parts={diffWords(entry.finalText, result.text)} />
          <div className="flex flex-wrap items-center gap-2">
            <Button
              variant="ghost"
              size="sm"
              disabled={copy.isPending}
              onClick={() => copy.mutate(result.text)}
            >
              {copy.isSuccess ? (
                <Check className="size-3.5" aria-hidden="true" />
              ) : (
                <Copy className="size-3.5" aria-hidden="true" />
              )}
              <Trans>Copy result</Trans>
            </Button>
            <Button
              variant="ghost"
              size="sm"
              disabled={
                keep.isPending ||
                keep.isSuccess ||
                result.text === entry.finalText
              }
              onClick={() => keep.mutate(result.text)}
            >
              <Check className="size-3.5" aria-hidden="true" />
              {keep.isSuccess ? (
                <Trans>Kept as final text</Trans>
              ) : (
                <Trans>Keep as final text</Trans>
              )}
            </Button>
          </div>
          {(keep.isError || copy.isError) && (
            <p role="alert" className="text-destructive text-xs">
              {keep.error?.message ?? (
                <Trans>Could not copy the text. Select it to copy it.</Trans>
              )}
            </p>
          )}
        </div>
      )}
    </div>
  );
}

/**
 * The text cleanup produced and, when it fell back to the words as heard,
 * why; throws when there is no text at all.
 */
function cleanedText(
  outcome: RefineOutcome,
  modelError: unknown,
  seconds: number,
): { text: string; note: string | null } {
  switch (outcome.type) {
    case "cleaned":
    case "rewritten":
      return { text: outcome.text, note: null };
    case "rewriteFailed":
      return { text: outcome.text, note: rewriteFailedNotice(outcome.reason) };
    case "raw": {
      const error = modelError instanceof Error ? modelError.message : "";
      const note =
        outcome.reason === "tooShort"
          ? null
          : outcome.reason === "timedOut"
            ? t`Your model didn't answer within ${seconds} seconds, so this is the text as heard.`
            : outcome.reason === "noModel"
              ? t`No AI model is available, so this is the text as heard.`
              : outcome.reason === "failed" && error
                ? t`Your model failed (${error}), so this is the text as heard.`
                : t`Your model couldn't clean this up, so this is the text as heard.`;
      return { text: outcome.text, note };
    }
    default:
      throw new Error(t`There's nothing to clean up.`);
  }
}
