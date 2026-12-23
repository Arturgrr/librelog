import { commands as agentCommands } from "@anlg/plugin-agent";

import type { InputModality, ListModelsResult } from "./list-common";

import { isAppStoreBuild } from "~/shared/app-store";

export const ANTIGRAVITY_PROVIDER = "antigravity";
/** Leaves the model to the one chosen in Antigravity. */
export const ANTIGRAVITY_DEFAULT_MODEL = "default";

export const antigravityStatusQuery = {
  queryKey: ["antigravity-status"] as const,
  queryFn: async () => {
    // The App Store build can't start other programs.
    if (isAppStoreBuild()) return "unsupported" as const;
    const result = await agentCommands.antigravityStatus();
    if (result.status === "error") throw new Error(result.error);
    return result.data;
  },
};

// Settings asks every few seconds, and each answer starts the tool.
const RECHECK_MS = 30_000;
let checked: { at: number; available: Promise<boolean> } | null = null;

export function forgetAntigravityCheck() {
  checked = null;
}

export function checkAntigravityAvailability(): Promise<boolean> {
  const now = Date.now();
  if (!checked || now - checked.at > RECHECK_MS) {
    checked = {
      at: now,
      available: antigravityStatusQuery
        .queryFn()
        .then((status) => status === "ready")
        .catch(() => false),
    };
  }
  return checked.available;
}

export async function listAntigravityModels(): Promise<ListModelsResult> {
  const result = await agentCommands.antigravityModels();
  if (result.status === "error") throw new Error(result.error);
  const models = [ANTIGRAVITY_DEFAULT_MODEL, ...result.data];
  return {
    models,
    ignored: [],
    metadata: Object.fromEntries(
      models.map((model) => [
        model,
        { input_modalities: ["text"] as InputModality[] },
      ]),
    ),
  };
}
