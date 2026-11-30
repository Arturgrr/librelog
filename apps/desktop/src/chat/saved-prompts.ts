import { useMemo } from "react";

import { useConfigValue } from "~/shared/config";

export type SavedPrompt = { id: string; name: string; text: string };

export const MAX_PROMPT_NAME_LENGTH = 40;
export const MAX_PROMPT_TEXT_LENGTH = 4_000;

export function parseSavedPrompts(raw: string | undefined): SavedPrompt[] {
  try {
    const parsed = JSON.parse(raw || "[]") as unknown;
    if (!Array.isArray(parsed)) return [];
    return parsed.filter(
      (entry): entry is SavedPrompt =>
        typeof entry?.id === "string" &&
        typeof entry?.name === "string" &&
        typeof entry?.text === "string" &&
        Boolean(normalizePromptName(entry.name)) &&
        Boolean(entry.text.trim()),
    );
  } catch {
    return [];
  }
}

export function useSavedPrompts(): SavedPrompt[] {
  const raw = useConfigValue("chat_saved_prompts");
  return useMemo(() => parseSavedPrompts(raw), [raw]);
}

/** What follows "/" in the chat: lowercase, with dashes for spaces. */
export function normalizePromptName(name: string): string {
  return name
    .trim()
    .replace(/^\/+/, "")
    .toLowerCase()
    .replace(/\s+/g, "-")
    .replace(/[^\p{L}\p{N}_-]/gu, "")
    .slice(0, MAX_PROMPT_NAME_LENGTH);
}

/**
 * A message that starts with "/name" of a saved prompt becomes that prompt,
 * followed by whatever was typed after the name.
 */
export function expandSlashPrompt(
  message: string,
  prompts: readonly SavedPrompt[],
): string {
  const match = /^\/(\S+)(?:\s+([\s\S]*))?$/u.exec(message.trim());
  if (!match) return message;
  const name = normalizePromptName(match[1]);
  const prompt = prompts.find(
    (candidate) => normalizePromptName(candidate.name) === name,
  );
  if (!prompt) return message;
  const rest = match[2]?.trim();
  return rest ? `${prompt.text.trim()}\n\n${rest}` : prompt.text.trim();
}
