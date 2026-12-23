import { t } from "@lingui/core/macro";

import {
  commands as dictation,
  type ScriptContext,
} from "@anlg/plugin-dictation";
import { toast } from "@anlg/ui/components/ui/toast";

import { useConfigValue } from "~/shared/config";

export const MAX_DICTATION_SCRIPTS = 20;

/** One TypeScript function over a dictation's text, as Settings keeps it. */
export type DictationScript = {
  id: string;
  name: string;
  source: string;
  enabled: boolean;
  /** The hash of the source allowed to use the network; any change ends it. */
  approved: string | null;
};

/** What a new script starts from. */
export const SCRIPT_TEMPLATE = `export default (
  text: string,
  context: { app: string | null; language: string | null },
) => {
  return text.replaceAll("->", "→");
};
`;

export function parseDictationScripts(value: unknown): DictationScript[] {
  let parsed: unknown;
  try {
    parsed = typeof value === "string" ? JSON.parse(value) : value;
  } catch {
    return [];
  }
  if (!Array.isArray(parsed)) return [];
  return parsed
    .flatMap((entry): DictationScript[] => {
      if (!entry || typeof entry !== "object") return [];
      const { id, name, source, enabled, approved } = entry as Record<
        string,
        unknown
      >;
      if (typeof id !== "string" || !id || typeof source !== "string")
        return [];
      return [
        {
          id,
          name: typeof name === "string" ? name : "",
          source,
          enabled: enabled === true,
          approved: typeof approved === "string" ? approved : null,
        },
      ];
    })
    .slice(0, MAX_DICTATION_SCRIPTS);
}

export function useDictationScripts() {
  return parseDictationScripts(useConfigValue("dictation_scripts"));
}

export function dictationScriptName(script: Pick<DictationScript, "name">) {
  return script.name.trim() || t`Untitled script`;
}

/**
 * `text` through the scripts that are on. One that fails leaves the text as it
 * was, and says so.
 */
export async function runDictationScripts(
  text: string,
  scripts: DictationScript[],
  context: ScriptContext,
): Promise<string> {
  const enabled = scripts.filter((script) => script.enabled);
  if (enabled.length === 0) return text;
  try {
    const result = await dictation.runDictationScripts(
      text,
      enabled.map(({ id, source, approved }) => ({ id, source, approved })),
      context,
    );
    if (result.status === "error") throw new Error(result.error);
    for (const failure of result.data.failures) {
      const script = enabled.find((entry) => entry.id === failure.id);
      const name = script ? dictationScriptName(script) : failure.id;
      const message = failure.message;
      toast.warning(
        t`The script ${name} didn't run, so it changed nothing: ${message}`,
      );
    }
    return result.data.text;
  } catch (error) {
    console.error("[dictation] scripts", error);
    return text;
  }
}
