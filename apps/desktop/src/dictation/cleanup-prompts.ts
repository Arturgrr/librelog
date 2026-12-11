import { t } from "@lingui/core/macro";

import type { DictationMode } from "./modes";

import { useConfigValue } from "~/shared/config";

export const MAX_CLEANUP_PROMPTS = 20;
/** Within what dictation-core keeps of a prompt. */
export const MAX_CLEANUP_PROMPT_LENGTH = 4_000;

/** A mode's choice that no prompt applies there, whatever the active one. */
export const NO_CLEANUP_PROMPT = "none";

/**
 * A named prompt a dictation is rewritten with in place of cleanup, with an
 * optional shortcut that makes it the active one.
 */
export type CleanupPrompt = {
  id: string;
  name: string;
  prompt: string;
  shortcut: string;
};

const text = (value: unknown) => (typeof value === "string" ? value : "");

export function parseCleanupPrompts(value: unknown): CleanupPrompt[] {
  let parsed: unknown;
  try {
    parsed = typeof value === "string" ? JSON.parse(value) : value;
  } catch {
    return [];
  }
  if (!Array.isArray(parsed)) return [];
  return parsed
    .flatMap((entry): CleanupPrompt[] => {
      if (!entry || typeof entry !== "object") return [];
      const { id, name, prompt, shortcut } = entry as Record<string, unknown>;
      if (typeof id !== "string" || !id || id === NO_CLEANUP_PROMPT) return [];
      return [
        {
          id,
          name: text(name),
          prompt: text(prompt).slice(0, MAX_CLEANUP_PROMPT_LENGTH),
          shortcut: text(shortcut),
        },
      ];
    })
    .slice(0, MAX_CLEANUP_PROMPTS);
}

export function useCleanupPrompts() {
  return parseCleanupPrompts(useConfigValue("dictation_cleanup_prompts"));
}

/**
 * The prompt a dictation is rewritten with: the one its mode chose, none
 * where its mode chose none, or else the active one. A mode's prompt that
 * was deleted counts as no choice. Null for none, or for a prompt with no
 * text.
 */
export function chooseCleanupPrompt({
  prompts,
  active,
  mode,
}: {
  prompts: readonly CleanupPrompt[];
  active: string;
  mode: Pick<DictationMode, "promptId"> | null;
}): CleanupPrompt | null {
  const own = mode?.promptId;
  const id =
    own === NO_CLEANUP_PROMPT || prompts.some((entry) => entry.id === own)
      ? own
      : active;
  const prompt = prompts.find((entry) => entry.id === id);
  return prompt?.prompt.trim() ? prompt : null;
}

/** A prompt's name, or what stands in for one left empty. */
export function cleanupPromptName(prompt: CleanupPrompt) {
  return prompt.name.trim() || t`Untitled prompt`;
}

/** The prompts Librelog offers to start from. */
export function cleanupPromptTemplates(): { name: string; prompt: string }[] {
  return [
    {
      name: t`Email`,
      prompt: t`Write this as a clear, friendly email. Add a greeting and a sign-off if they are missing, keep every name, date and number, and don't add a subject line.`,
    },
    {
      name: t`Summarize`,
      prompt: t`Summarize this in a few short sentences, or as a short bulleted list when it covers several points. Keep names, numbers and decisions.`,
    },
    {
      name: t`Prompt Engineer`,
      prompt: t`Turn this into a short, clear prompt for a coding agent. State the task first, then the files, constraints and what done looks like. Keep file names, commands, code and error messages exactly as said, leave out filler, and write it as an instruction to the agent, not as a reply.`,
    },
  ];
}
