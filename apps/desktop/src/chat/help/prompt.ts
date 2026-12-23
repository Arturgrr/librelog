import { findDocSections, loadDocSections } from "./docs";

// Room for docs beside the question: small enough for the built-in
// models' context, larger for a provider's.
export const BUILTIN_DOCS_BUDGET = 6_000;
export const PROVIDER_DOCS_BUDGET = 16_000;

export function helpSystemPrompt({
  settings,
  language,
}: {
  settings: string;
  language: string;
}) {
  return [
    "You are Librelog's built-in help. Librelog is a local-first desktop app that records and transcribes meetings, takes dictation, writes AI summaries and keeps notes.",
    "Answer questions about using Librelog: where a setting is, how a feature works, why something behaves as it does and how to fix it.",
    "Base every answer on the documentation excerpts sent with the question and on the user's current settings below. When they don't cover the question, say that you don't know rather than guessing, and suggest Settings > Diagnostics and recovery or the Help page of the docs.",
    "Name the exact page and setting to change, such as Settings > Dictation > Dictation shortcuts, and keep steps short and numbered. Settings keys below are internal names: describe settings by the names the app shows.",
    "You can't see or change the user's notes or settings, and you don't have tools; tell the user what to click instead.",
    `Reply in the language with code "${language}" unless the user writes in another language.`,
    "",
    "The user's current settings (key: value):",
    settings || "(none read)",
  ].join("\n");
}

/** The docs sections that may answer `question`, for the question's message. */
export async function helpDocsContext(question: string, budget: number) {
  const sections = findDocSections(await loadDocSections(), question, budget);
  if (sections.length === 0) return null;
  return [
    "Documentation excerpts that may answer the question:",
    ...sections.map(
      (section) =>
        `### ${section.heading} (docs/${section.page})\n${section.text}`,
    ),
  ].join("\n\n");
}
