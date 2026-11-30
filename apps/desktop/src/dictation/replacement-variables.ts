import type { Replacement } from "@anlg/plugin-dictation";

// What a replacement's text may hold to be filled in when it is typed.
const VARIABLE = /\{(date|time|weekday|newline)\}/i;

/**
 * `replacements` with each variable in their text filled in for `now`, in the
 * system's own date and time formats. Any other text in braces is typed as
 * saved.
 */
export function fillReplacementVariables(
  replacements: Replacement[],
  now: Date,
  locale?: string,
): Replacement[] {
  if (!replacements.some((entry) => VARIABLE.test(entry.to))) {
    return replacements;
  }
  const values: Record<string, () => string> = {
    date: () => now.toLocaleDateString(locale),
    time: () => now.toLocaleTimeString(locale, { timeStyle: "short" }),
    weekday: () => now.toLocaleDateString(locale, { weekday: "long" }),
    newline: () => "\n",
  };
  return replacements.map((entry) => ({
    ...entry,
    to: entry.to.replace(new RegExp(VARIABLE, "gi"), (_, name: string) =>
      values[name.toLowerCase()](),
    ),
  }));
}
