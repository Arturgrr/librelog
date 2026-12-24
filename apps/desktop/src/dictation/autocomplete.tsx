import { useQuery } from "@tanstack/react-query";
import { Channel } from "@tauri-apps/api/core";
import { create } from "zustand";

import {
  type AutocompleteModel,
  type AutocompleteUpdate,
  commands as dictation,
  type ContextExclusions,
} from "@anlg/plugin-dictation";
import type { LlmModelEntry } from "@anlg/plugin-local-llm";
import { commands as shortcuts, events } from "@anlg/plugin-shortcut";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { shortcutsReleased, useDictationStatus } from "./state";

import { ensureBuiltinServer } from "~/ai/builtin-fetch";
import { isCleanupOnlyModel } from "~/ai/cleanup-only-model";
import {
  type LLMConnectionInfo,
  useLLMConnection,
} from "~/ai/hooks/useLLMConnection";
import { llmRunsOnThisComputer } from "~/settings/ai/llm/browse";
import { builtinQueries } from "~/settings/ai/shared/list-builtin";
import { useSettingsReady } from "~/settings/queries";
import { useConfigValue } from "~/shared/config";
import { useShortcutKeys } from "~/shortcuts/bindings";
import { shortcutKeys, useKeyLabel } from "~/shortcuts/keys";
import { useListener } from "~/stt/contexts";

/** The built-in server stops when nobody has used it for a while. */
const RESTART_AFTER_MS = 5_000;
const RESTART_AT_MOST_AFTER_MS = 5 * 60_000;

/** A local model that continues bare text: a built-in one, or a server's. */
export type AutocompleteChoice =
  | { type: "builtin"; model: string }
  | { type: "server"; model: AutocompleteModel };

const COMPLETING_SERVERS = ["ollama", "lmstudio", "unsloth"];

/**
 * The selected AI model when it runs on this computer and can continue text,
 * else a downloaded built-in one. Never a model elsewhere.
 */
export function autocompleteChoice(
  conn: Pick<
    LLMConnectionInfo,
    "providerId" | "modelId" | "baseUrl" | "apiKey"
  > | null,
  runsHere: boolean,
  builtin: string[],
  chosen: string,
): AutocompleteChoice | null {
  if (conn && runsHere && !isCleanupOnlyModel(conn.modelId)) {
    if (conn.providerId === "builtin")
      return { type: "builtin", model: conn.modelId };
    if (COMPLETING_SERVERS.includes(conn.providerId))
      return {
        type: "server",
        model: {
          baseUrl: conn.baseUrl,
          model: conn.modelId,
          apiKey: conn.apiKey || null,
          ollama: conn.providerId === "ollama",
        },
      };
  }
  const model = builtin.includes(chosen) ? chosen : builtin[0];
  return model ? { type: "builtin", model } : null;
}

export function usableBuiltinModels(models: LlmModelEntry[] | undefined) {
  return (models ?? []).filter(
    ({ id, downloaded, admission }) =>
      downloaded && admission.fit !== "tooLarge" && !isCleanupOnlyModel(id),
  );
}

export type AutocompleteState =
  | { type: "off" }
  | { type: "noModel" }
  | { type: "noExclusions" }
  | { type: "paused"; reason: "meeting" | "shortcuts" }
  | { type: "starting" }
  | { type: "running" }
  | { type: "failed"; message: string };

export const useAutocompleteStatus = create<{
  state: AutocompleteState;
  /** Why the key that takes a suggestion can't be used, if it can't. */
  keyError: string | null;
}>(() => ({ state: { type: "off" }, keyError: null }));

// The key and the suggestions each change one at a time, in order.
let keys: Promise<unknown> = Promise.resolve();
let runs: Promise<unknown> = Promise.resolve();

export function waitForAutocompleteKeyCleanup() {
  return keys;
}

function configureKey(accept: string[], showing: boolean) {
  keys = keys
    .then(() => shortcuts.configureAutocomplete(accept, showing))
    .then((result) => {
      if (accept.length > 0)
        useAutocompleteStatus.setState({
          keyError: result.status === "error" ? result.error : null,
        });
    })
    .catch((error) => console.error("[autocomplete] key", error));
}

function changeRun(run: () => Promise<unknown>) {
  runs = runs
    .then(run)
    .catch((error) => console.error("[autocomplete]", error));
}

/** The model autocomplete uses now; undefined while that isn't known yet. */
export function useAutocompleteChoice() {
  const { conn } = useLLMConnection();
  const chosen = useConfigValue("autocomplete_model");
  const enabled = useConfigValue("autocomplete_enabled");
  const builtin = useQuery({
    ...builtinQueries.models(),
    enabled,
    retry: false,
  });
  if (builtin.isPending) return undefined;
  return autocompleteChoice(
    conn,
    conn !== null && llmRunsOnThisComputer(conn),
    usableBuiltinModels(builtin.data).map(({ id }) => id),
    chosen,
  );
}

/**
 * Suggests how the text goes on in the field in front, while it is on. It
 * stops during a meeting, whose transcription needs the computer more, and
 * while the shortcuts are paused, since its key couldn't take a suggestion.
 */
export function AutocompleteLifecycle() {
  const settingsReady = useSettingsReady();
  const enabled = useConfigValue("autocomplete_enabled");
  const intelligenceDisabled = useConfigValue("intelligence_disabled");
  if (!settingsReady || !enabled || intelligenceDisabled) return null;
  return <EnabledAutocomplete />;
}

function EnabledAutocomplete() {
  const choice = useAutocompleteChoice();
  const exclusions = useConfigValue("dictation_context_exclusions");
  const windowText = useConfigValue("autocomplete_window_text");
  const accept = useShortcutKeys("autocomplete_shortcut");
  const label = useKeyLabel();
  const meeting = useListener(
    (state) => state.live.status !== "inactive" || state.live.loading,
  );
  const released = useDictationStatus(shortcutsReleased);

  const held: AutocompleteState | null =
    choice === undefined
      ? { type: "starting" }
      : choice === null
        ? { type: "noModel" }
        : !exclusions
          ? { type: "noExclusions" }
          : meeting
            ? { type: "paused", reason: "meeting" }
            : released
              ? { type: "paused", reason: "shortcuts" }
              : null;
  if (held || !choice || !exclusions)
    return <AutocompleteHeld key={JSON.stringify(held)} state={held} />;
  const run = {
    choice,
    exclusions,
    windowText,
    accept,
    keyLabel: shortcutKeys(accept[0] ?? "")
      .map(label)
      .join(" "),
  };
  return <AutocompleteRun key={JSON.stringify(run)} {...run} />;
}

function AutocompleteHeld({ state }: { state: AutocompleteState | null }) {
  useMountEffect(() => {
    if (state) useAutocompleteStatus.setState({ state });
    return () => useAutocompleteStatus.setState({ state: { type: "off" } });
  });
  return null;
}

function AutocompleteRun({
  choice,
  exclusions,
  windowText,
  accept,
  keyLabel,
}: {
  choice: AutocompleteChoice;
  exclusions: ContextExclusions;
  windowText: boolean;
  accept: string[];
  keyLabel: string;
}) {
  useMountEffect(() => {
    let mounted = true;
    let restart: ReturnType<typeof setTimeout> | undefined;
    let wait = RESTART_AFTER_MS;
    let unlisten: (() => void) | undefined;
    const set = (state: AutocompleteState) => {
      if (mounted) useAutocompleteStatus.setState({ state });
    };
    const failed = (message: string) => {
      if (!mounted) return;
      set({ type: "failed", message });
      configureKey(accept, false);
      clearTimeout(restart);
      restart = setTimeout(start, wait);
      wait = Math.min(wait * 2, RESTART_AT_MOST_AFTER_MS);
    };
    const start = () =>
      changeRun(async () => {
        if (!mounted) return;
        try {
          const model = await resolveModel(choice);
          if (!mounted) return;
          const updates = new Channel<AutocompleteUpdate>();
          updates.onmessage = (update) => {
            if (!mounted) return;
            if (update.type === "failed") return failed(update.message);
            if (update.showing) wait = RESTART_AFTER_MS;
            configureKey(accept, update.showing);
          };
          const result = await dictation.startAutocomplete(
            { model, exclusions, windowText, keyLabel },
            updates,
          );
          if (result.status === "error") throw new Error(result.error);
          set({ type: "running" });
        } catch (error) {
          failed(error instanceof Error ? error.message : String(error));
        }
      });
    set({ type: "starting" });
    configureKey(accept, false);
    start();
    void events.autocompleteShortcutEvent
      .listen(() => {
        void dictation.acceptAutocomplete(exclusions).then((result) => {
          if (result.status === "error")
            console.warn("[autocomplete] not inserted", result.error);
        }, console.error);
      })
      .then((stop) => {
        if (mounted) unlisten = stop;
        else stop();
      }, console.error);
    return () => {
      mounted = false;
      clearTimeout(restart);
      unlisten?.();
      configureKey([], false);
      useAutocompleteStatus.setState({
        state: { type: "off" },
        keyError: null,
      });
      changeRun(() => dictation.stopAutocomplete());
    };
  });
  return null;
}

async function resolveModel(
  choice: AutocompleteChoice,
): Promise<AutocompleteModel> {
  if (choice.type === "server") return choice.model;
  const endpoint = await ensureBuiltinServer(choice.model);
  return {
    baseUrl: endpoint.baseUrl,
    model: endpoint.model,
    apiKey: endpoint.apiKey,
    ollama: false,
  };
}
