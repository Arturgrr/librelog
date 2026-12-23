import { createAnthropic } from "@ai-sdk/anthropic";
import { createAzure } from "@ai-sdk/azure";
import { createGoogleGenerativeAI } from "@ai-sdk/google";
import { createOpenAI } from "@ai-sdk/openai";
import { createOpenAICompatible } from "@ai-sdk/openai-compatible";
import { createOpenRouter } from "@openrouter/ai-sdk-provider";
import {
  defaultSettingsMiddleware,
  extractReasoningMiddleware,
  wrapLanguageModel,
} from "ai";
import { useCallback, useMemo } from "react";

import type { AIProviderStorage } from "@anlg/store";

import { createAntigravityModel } from "../antigravity-model";
import { createAppleFoundationModel } from "../apple-foundation-model";
import {
  BUILTIN_PLACEHOLDER_BASE_URL,
  createBuiltinFetch,
  ensureBuiltinServer,
} from "../builtin-fetch";
import {
  createLocalCliModel,
  LOCAL_CLI_MODELS,
  LOCAL_CLI_PROVIDER,
} from "../cli-model";
import { withPrivateDataHidden } from "../private-data";
import { providerFetch } from "../provider-fetch";
import {
  normalizeReasoningEffort,
  type ReasoningEffort,
  reasoningProviderOptions,
} from "../reasoning-effort";
import { streamOnlyGenerationMiddleware } from "../stream-only-generation";

import { llmRunsOnThisComputer } from "~/settings/ai/llm/browse";
import { type ProviderId, PROVIDERS } from "~/settings/ai/llm/shared";
import {
  CHATGPT_API_BASE_URL,
  createSubscriptionFetch,
  usesSubscriptionFetch,
} from "~/settings/ai/llm/subscriptions";
import { getProviderSelectionBlockers } from "~/settings/ai/shared/eligibility";
import {
  providerRowId,
  useAiProvider,
  useAiProviders,
} from "~/settings/providers";
import { useSettingsReady } from "~/settings/queries";
import { useConnections } from "~/settings/servers/api";
import { isAppStoreBuild } from "~/shared/app-store";
import { useConfigValues } from "~/shared/config";
import {
  blockedServer,
  loadConnections,
  loadNoteModels,
  type TeamEndpoint,
  useBlockedServer,
  useNoteModels,
} from "~/spaces/models";
import { loadNoteSpace, type Team } from "~/spaces/queries";

// App attribution per https://openrouter.ai/docs/app-attribution.
const OPENROUTER_APP_URL = "https://github.com/Arturgrr/librelog";
const OPENROUTER_APP_NAME = "Librelog";
const OPENROUTER_APP_CATEGORIES = "writing-assistant,personal-agent";

type LanguageModelV3 = Parameters<typeof wrapLanguageModel>[0]["model"];

export type LLMConnectionInfo = {
  providerId: ProviderId;
  modelId: string;
  baseUrl: string;
  apiKey: string;
  reasoningEffort: ReasoningEffort;
};

export type LLMConnectionStatus =
  | { status: "pending"; reason: "managed_disabled" | "settings_loading" }
  | { status: "pending"; reason: "missing_provider" }
  | { status: "pending"; reason: "missing_model"; providerId: ProviderId }
  | { status: "error"; reason: "provider_not_found"; providerId: string }
  | {
      status: "error";
      reason: "missing_config";
      providerId: ProviderId;
      missing: Array<"base_url" | "api_key">;
    }
  // The chosen model runs on a company's server, which this can't go to.
  | {
      status: "error";
      reason: "company_server";
      providerId: ProviderId;
      serverName: string;
    }
  | { status: "success"; providerId: ProviderId };

type LLMConnectionResult = {
  conn: LLMConnectionInfo | null;
  status: LLMConnectionStatus;
};

/** The model for a note's work, or for personal work when no note is given. */
export const useLanguageModel = (
  sessionId?: string,
): LanguageModelV3 | null => {
  const { conn } = useLLMConnection(sessionId);

  return useMemo(() => (conn ? createLanguageModel(conn) : null), [conn]);
};

/**
 * The model dictation cleanup runs on: the one chosen for it in Settings ›
 * Dictation, or the selected AI model when none is chosen or the chosen one
 * can't be used now.
 */
export const useDictationCleanupModel = (): LanguageModelV3 | null => {
  const conn = useDictationCleanupConnection();
  const cli = useDictationCleanupCli();
  return useMemo(() => {
    if (cli) return withPrivateDataHidden(createLocalCliModel(cli));
    return conn ? createLanguageModel(conn) : null;
  }, [conn, cli]);
};

/**
 * Whether dictation cleanup's model runs on this computer, as Neutral voice
 * needs. A command-line tool sends the words to its own service, so it doesn't.
 */
export const useDictationCleanupRunsLocally = (): boolean => {
  const conn = useDictationCleanupConnection();
  const cli = useDictationCleanupCli();
  return !cli && !!conn && llmRunsOnThisComputer(conn);
};

/**
 * Loads dictation cleanup's model ahead of time when it runs on this
 * computer, so the first words to clean up don't wait for it. Returns a
 * function that starts loading it; it does nothing for a model elsewhere.
 */
export const useDictationCleanupPrewarm = (): (() => void) => {
  const conn = useDictationCleanupConnection();
  const cli = useDictationCleanupCli();
  return useMemo(() => {
    if (cli || !conn) return () => {};
    return () => void prewarmLanguageModel(conn).catch(() => {});
  }, [conn, cli]);
};

/**
 * Loads the selected AI model ahead of time when it runs on this computer, so
 * a meeting's summary doesn't wait for it. Returns a function that starts
 * loading it; it does nothing for a model elsewhere.
 */
export const useLanguageModelPrewarm = (): (() => void) => {
  const { conn } = useLLMConnection();
  return useMemo(() => {
    if (!conn) return () => {};
    return () => void prewarmLanguageModel(conn).catch(() => {});
  }, [conn]);
};

/** Asks a model running on this computer to load, without generating. */
export async function prewarmLanguageModel(
  conn: Pick<LLMConnectionInfo, "providerId" | "modelId" | "baseUrl">,
  deps: {
    ensureServer: (model: string) => Promise<unknown>;
    fetch: typeof fetch;
  } = { ensureServer: ensureBuiltinServer, fetch: providerFetch },
): Promise<void> {
  if (conn.providerId === "builtin") {
    await deps.ensureServer(conn.modelId);
    return;
  }
  if (conn.providerId === "ollama") {
    // An empty prompt loads the model and keeps it, generating nothing.
    const origin = new URL(conn.baseUrl.replace(/\/v1\/?$/, "")).origin;
    await deps.fetch(`${origin}/api/generate`, {
      method: "POST",
      headers: { "Content-Type": "application/json", Origin: origin },
      body: JSON.stringify({ model: conn.modelId, keep_alive: "10m" }),
    });
  }
}

/** Whether cleanup can run on a command-line tool: the agent plugin is only in direct builds. */
export const localCliCleanupAvailable = () => !isAppStoreBuild();

/** The command-line tool chosen for cleanup, when one is chosen and can run here. */
const useDictationCleanupCli = (): string | null => {
  const settingsReady = useSettingsReady();
  const {
    intelligence_disabled,
    dictation_cleanup_provider,
    dictation_cleanup_model,
  } = useConfigValues([
    "intelligence_disabled",
    "dictation_cleanup_provider",
    "dictation_cleanup_model",
  ] as const);
  if (
    !settingsReady ||
    intelligence_disabled ||
    dictation_cleanup_provider !== LOCAL_CLI_PROVIDER ||
    !localCliCleanupAvailable()
  ) {
    return null;
  }
  return (LOCAL_CLI_MODELS as readonly string[]).includes(
    dictation_cleanup_model ?? "",
  )
    ? dictation_cleanup_model
    : null;
};

const useDictationCleanupConnection = (): LLMConnectionInfo | null => {
  const main = useLLMConnection();
  const settingsReady = useSettingsReady();
  const {
    intelligence_disabled,
    dictation_cleanup_provider,
    dictation_cleanup_model,
  } = useConfigValues([
    "intelligence_disabled",
    "dictation_cleanup_provider",
    "dictation_cleanup_model",
  ] as const);
  const providerConfig = useAiProvider("llm", dictation_cleanup_provider) as
    | AIProviderStorage
    | undefined;

  const { data: servers } = useConnections();
  const conn = useMemo(() => {
    if (
      !settingsReady ||
      intelligence_disabled ||
      !dictation_cleanup_provider ||
      !dictation_cleanup_model
    ) {
      return main.conn;
    }
    // Cleanup is a short rewrite, so the chosen model runs at its own default
    // effort rather than the one set for the main model.
    const chosen = resolveLLMConnection({
      providerId: dictation_cleanup_provider,
      modelId: dictation_cleanup_model,
      reasoningEffort: "default",
      providerConfig,
    });
    // What is dictated is personal, so a company's server never gets it.
    return chosen.conn &&
      !blockedServer(chosen.conn.baseUrl, null, servers ?? [])
      ? chosen.conn
      : main.conn;
  }, [
    main.conn,
    servers,
    settingsReady,
    intelligence_disabled,
    dictation_cleanup_provider,
    dictation_cleanup_model,
    providerConfig,
  ]);

  return conn;
};

/**
 * A model a feature lets the person pick for itself, and whether it runs on
 * this computer; null while AI is off or its provider isn't set up.
 */
export const useChosenLanguageModel = (choice: {
  provider: string;
  model: string;
}): { model: LanguageModelV3; name: string; local: boolean } | null => {
  const create = useLanguageModelFactory();
  const provider = useAiProvider("llm", choice.provider) as
    | AIProviderStorage
    | undefined;
  return useMemo(() => {
    if (!choice.provider || !choice.model) return null;
    const model = create(choice);
    if (!model) return null;
    const baseUrl =
      provider?.base_url?.trim() ||
      PROVIDERS.find(({ id }) => id === choice.provider)?.baseUrl?.trim() ||
      "";
    return {
      model,
      name: `${choice.provider}/${choice.model}`,
      local: llmRunsOnThisComputer({
        providerId: choice.provider,
        modelId: choice.model,
        baseUrl,
      }),
    };
  }, [create, choice.provider, choice.model, provider]);
};

/**
 * The model for a one-off pick, such as regenerating a note's summary with
 * another model; null when that provider isn't set up, or runs on a company's
 * server the note is not from.
 */
export const useNoteModelFactory = () => {
  const connectionFor = useLLMConnectionFactory();
  return useCallback(
    async (choice: { provider: string; model: string }, sessionId: string) => {
      const conn = connectionFor(choice);
      return conn
        ? loadNoteLanguageModel(sessionId, conn, { picked: true })
        : null;
    },
    [connectionFor],
  );
};

/** The model for a one-off pick in personal work, such as the help chat. */
export const useLanguageModelFactory = () => {
  const connectionFor = useLLMConnectionFactory();
  const { data: servers } = useConnections();
  return useCallback(
    (choice: { provider: string; model: string }): LanguageModelV3 | null => {
      const conn = connectionFor(choice);
      return conn && !blockedServer(conn.baseUrl, null, servers ?? [])
        ? createLanguageModel(conn)
        : null;
    },
    [connectionFor, servers],
  );
};

const useLLMConnectionFactory = () => {
  const providers = useAiProviders("llm");
  const {
    intelligence_disabled,
    current_llm_provider,
    current_llm_model,
    current_llm_reasoning_effort,
  } = useConfigValues([
    "intelligence_disabled",
    "current_llm_provider",
    "current_llm_model",
    "current_llm_reasoning_effort",
  ] as const);

  return useCallback(
    (choice: { provider: string; model: string }): LLMConnectionInfo | null => {
      if (intelligence_disabled) return null;
      const isMain =
        choice.provider === current_llm_provider &&
        choice.model === current_llm_model;
      const { conn } = resolveLLMConnection({
        providerId: choice.provider,
        modelId: choice.model,
        reasoningEffort: isMain
          ? normalizeReasoningEffort(current_llm_reasoning_effort)
          : "default",
        providerConfig: providers[providerRowId("llm", choice.provider)] as
          | AIProviderStorage
          | undefined,
      });
      return conn;
    },
    [
      providers,
      intelligence_disabled,
      current_llm_provider,
      current_llm_model,
      current_llm_reasoning_effort,
    ],
  );
};

const teamConnection = (endpoint: TeamEndpoint): LLMConnectionInfo => ({
  providerId: "custom",
  modelId: endpoint.model,
  baseUrl: endpoint.baseUrl,
  apiKey: endpoint.apiKey,
  reasoningEffort: "default",
});

/** Keeps a connection from reaching a company server it has no business with. */
function guarded(
  result: LLMConnectionResult,
  server: { name: string } | null,
): LLMConnectionResult {
  if (!server || !result.conn) return result;
  return {
    conn: null,
    status: {
      status: "error",
      reason: "company_server",
      providerId: result.conn.providerId,
      serverName: server.name,
    },
  };
}

/**
 * How a language model is reached: the one chosen in Settings, or the
 * company's for a note of its space. Without a note the work is personal and
 * never goes to a company's server.
 */
export const useLLMConnection = (sessionId?: string): LLMConnectionResult => {
  const own = useOwnLLMConnection();
  const models = useNoteModels(sessionId, "llm");
  const blocked = useBlockedServer(
    own.conn?.baseUrl,
    models.status === "own" ? models.team : null,
  );
  const intelligenceOff =
    own.status.status === "pending" &&
    (own.status.reason === "managed_disabled" ||
      own.status.reason === "settings_loading");
  return useMemo<LLMConnectionResult>(() => {
    if (intelligenceOff) return own;
    if (models.status === "team") {
      return {
        conn: teamConnection(models.endpoint),
        status: { status: "success", providerId: "custom" },
      };
    }
    if (
      models.status === "loading" ||
      (!blocked.checked && own.conn?.providerId === "custom")
    ) {
      return {
        conn: null,
        status: { status: "pending", reason: "settings_loading" },
      };
    }
    return guarded(own, blocked.server);
  }, [
    own,
    intelligenceOff,
    models.status,
    models.status === "team" ? models.endpoint : null,
    blocked.checked,
    blocked.server,
  ]);
};

/**
 * The model for a note, read when the work starts: `own` is what Settings (or
 * a one-off pick) resolved to. Null when none is set up, or when `own` is on a
 * company's server and the note is not that company's. A `picked` model wins
 * over the company's; `ownOnly` gives none for a note on the company's models.
 */
export async function loadNoteLanguageModel(
  sessionId: string,
  own: LLMConnectionInfo | null,
  {
    picked = false,
    ownOnly = false,
  }: { picked?: boolean; ownOnly?: boolean } = {},
): Promise<LanguageModelV3 | null> {
  const space = await loadNoteSpace(sessionId);
  if (!picked) {
    const models = await loadNoteModels(space, "llm");
    if (models.status === "team") {
      return ownOnly
        ? null
        : createLanguageModel(teamConnection(models.endpoint));
    }
  }
  return own && !(await isBlocked(own, space.team))
    ? createLanguageModel(own)
    : null;
}

async function isBlocked(conn: LLMConnectionInfo, team: Team | null) {
  return blockedServer(conn.baseUrl, team, await loadConnections()) !== null;
}

export const useOwnLLMConnection = (): LLMConnectionResult => {
  const settingsReady = useSettingsReady();

  const {
    intelligence_disabled,
    current_llm_provider,
    current_llm_model,
    current_llm_reasoning_effort,
  } = useConfigValues([
    "intelligence_disabled",
    "current_llm_provider",
    "current_llm_model",
    "current_llm_reasoning_effort",
  ] as const);
  const providerConfig = useAiProvider("llm", current_llm_provider) as
    | AIProviderStorage
    | undefined;

  return useMemo<LLMConnectionResult>(
    () =>
      !settingsReady || intelligence_disabled
        ? {
            conn: null,
            status: {
              status: "pending",
              reason: intelligence_disabled
                ? "managed_disabled"
                : "settings_loading",
            },
          }
        : resolveLLMConnection({
            providerId: current_llm_provider,
            modelId: current_llm_model,
            reasoningEffort: normalizeReasoningEffort(
              current_llm_reasoning_effort,
            ),
            providerConfig,
          }),
    [
      settingsReady,
      intelligence_disabled,
      current_llm_model,
      current_llm_provider,
      current_llm_reasoning_effort,
      providerConfig,
    ],
  );
};

export const useLLMConnectionStatus = (
  sessionId?: string,
): LLMConnectionStatus => {
  const { status } = useLLMConnection(sessionId);
  return status;
};

const resolveLLMConnection = (params: {
  providerId: string | undefined;
  modelId: string | undefined;
  reasoningEffort: ReasoningEffort;
  providerConfig: AIProviderStorage | undefined;
}): LLMConnectionResult => {
  const {
    providerId: rawProviderId,
    modelId,
    reasoningEffort,
    providerConfig,
  } = params;

  if (!rawProviderId) {
    return {
      conn: null,
      status: { status: "pending", reason: "missing_provider" },
    };
  }

  const providerId = rawProviderId as ProviderId;

  if (!modelId) {
    return {
      conn: null,
      status: { status: "pending", reason: "missing_model", providerId },
    };
  }

  const providerDefinition = PROVIDERS.find((p) => p.id === providerId);

  if (!providerDefinition) {
    return {
      conn: null,
      status: {
        status: "error",
        reason: "provider_not_found",
        providerId: rawProviderId,
      },
    };
  }

  const baseUrl =
    providerConfig?.base_url?.trim() ||
    providerDefinition.baseUrl?.trim() ||
    "";
  const apiKey = providerConfig?.api_key?.trim() || "";

  const blockers = getProviderSelectionBlockers(
    providerDefinition.requirements,
    { config: { base_url: baseUrl, api_key: apiKey } },
  );

  if (blockers.length > 0) {
    const blocker = blockers[0];
    if (blocker.code === "missing_config") {
      return {
        conn: null,
        status: {
          status: "error",
          reason: "missing_config",
          providerId,
          missing: blocker.fields,
        },
      };
    }
  }

  return {
    conn: { providerId, modelId, baseUrl, apiKey, reasoningEffort },
    status: { status: "success", providerId },
  };
};

const wrapWithThinkingMiddleware = (
  model: LanguageModelV3,
): LanguageModelV3 => {
  return wrapLanguageModel({
    model,
    middleware: [
      extractReasoningMiddleware({ tagName: "think" }),
      extractReasoningMiddleware({ tagName: "thinking" }),
    ],
  });
};

const createLanguageModel = (conn: LLMConnectionInfo): LanguageModelV3 => {
  // Outside the other layers, so nothing they add to an answer is missed.
  const model = createConfiguredModel(conn);
  return llmRunsOnThisComputer(conn) ? model : withPrivateDataHidden(model);
};

const createConfiguredModel = (conn: LLMConnectionInfo): LanguageModelV3 => {
  const model = createProviderModel(conn);
  const providerOptions = reasoningProviderOptions(
    conn.providerId,
    conn.modelId,
    conn.reasoningEffort,
  );
  if (!providerOptions) {
    return model;
  }

  return wrapLanguageModel({
    model,
    middleware: defaultSettingsMiddleware({ settings: { providerOptions } }),
  });
};

const createProviderModel = (conn: LLMConnectionInfo): LanguageModelV3 => {
  switch (conn.providerId) {
    case "anthropic": {
      const provider = createAnthropic({
        fetch: providerFetch,
        baseURL: conn.baseUrl,
        apiKey: conn.apiKey,
        headers: {
          "anthropic-version": "2023-06-01",
          "anthropic-dangerous-direct-browser-access": "true",
        },
      });
      return wrapWithThinkingMiddleware(provider(conn.modelId));
    }

    case "claude": {
      const oauth = usesSubscriptionFetch(conn.providerId, conn.apiKey);
      const provider = createAnthropic({
        fetch: oauth
          ? createSubscriptionFetch(conn.providerId, conn.apiKey)
          : providerFetch,
        apiKey: oauth ? "oauth" : conn.apiKey,
        headers: {
          "anthropic-version": "2023-06-01",
          "anthropic-dangerous-direct-browser-access": "true",
        },
      });
      return wrapWithThinkingMiddleware(provider(conn.modelId));
    }

    case "chatgpt": {
      const oauth = usesSubscriptionFetch(conn.providerId, conn.apiKey);
      const provider = createOpenAI({
        fetch: oauth
          ? createSubscriptionFetch(conn.providerId, conn.apiKey)
          : providerFetch,
        baseURL: oauth ? CHATGPT_API_BASE_URL : conn.baseUrl,
        apiKey: oauth ? "oauth" : conn.apiKey,
      });
      const model = provider.responses(conn.modelId);
      return wrapWithThinkingMiddleware(
        oauth
          ? wrapLanguageModel({
              model,
              middleware: [
                // The SDK must serialize history as stateless before fetch
                // enforces the Codex request contract.
                defaultSettingsMiddleware({
                  settings: { providerOptions: { openai: { store: false } } },
                }),
                streamOnlyGenerationMiddleware,
              ],
            })
          : model,
      );
    }

    case "grok":
    case "github_copilot": {
      const provider = createOpenAICompatible({
        fetch: createSubscriptionFetch(conn.providerId, conn.apiKey),
        name: conn.providerId,
        baseURL: conn.baseUrl,
        apiKey: "oauth",
      });
      return wrapWithThinkingMiddleware(provider.chatModel(conn.modelId));
    }

    case "google_generative_ai": {
      const provider = createGoogleGenerativeAI({
        fetch: providerFetch,
        baseURL: conn.baseUrl,
        apiKey: conn.apiKey,
      });
      return wrapWithThinkingMiddleware(provider(conn.modelId));
    }

    case "openrouter": {
      const provider = createOpenRouter({
        fetch: providerFetch,
        apiKey: conn.apiKey,
        appName: OPENROUTER_APP_NAME,
        appUrl: OPENROUTER_APP_URL,
        headers: { "X-OpenRouter-Categories": OPENROUTER_APP_CATEGORIES },
      });
      return wrapWithThinkingMiddleware(provider.chat(conn.modelId));
    }

    case "openai": {
      const provider = createOpenAI({
        fetch: providerFetch,
        baseURL: conn.baseUrl,
        apiKey: conn.apiKey,
      });
      return wrapWithThinkingMiddleware(provider(conn.modelId));
    }

    case "azure_openai": {
      const provider = createAzure({
        fetch: providerFetch,
        baseURL: conn.baseUrl,
        apiKey: conn.apiKey,
      });
      return wrapWithThinkingMiddleware(provider(conn.modelId));
    }

    case "azure_ai": {
      const provider = createOpenAICompatible({
        fetch: providerFetch,
        name: "azure_ai",
        baseURL: conn.baseUrl,
        apiKey: conn.apiKey,
        headers: { "api-key": conn.apiKey },
      });
      return wrapWithThinkingMiddleware(provider.chatModel(conn.modelId));
    }

    case "ollama": {
      const ollamaOrigin = new URL(conn.baseUrl.replace(/\/v1\/?$/, "")).origin;
      const ollamaFetch: typeof fetch = async (input, init) => {
        const headers = new Headers(init?.headers);
        headers.set("Origin", ollamaOrigin);
        return providerFetch(input as RequestInfo | URL, {
          ...init,
          headers,
        });
      };
      const provider = createOpenAICompatible({
        fetch: ollamaFetch,
        name: conn.providerId,
        baseURL: conn.baseUrl,
      });
      return wrapWithThinkingMiddleware(provider.chatModel(conn.modelId));
    }

    case "antigravity":
      return createAntigravityModel(conn.modelId);

    case "apple_foundation":
      return createAppleFoundationModel(conn.modelId);

    case "builtin": {
      const provider = createOpenAICompatible({
        fetch: createBuiltinFetch(conn.modelId),
        name: conn.providerId,
        baseURL: BUILTIN_PLACEHOLDER_BASE_URL,
        supportsStructuredOutputs: true,
      });
      return wrapWithThinkingMiddleware(provider.chatModel(conn.modelId));
    }

    default: {
      const config: Parameters<typeof createOpenAICompatible>[0] = {
        fetch: providerFetch,
        name: conn.providerId,
        baseURL: conn.baseUrl,
      };
      if (conn.apiKey) {
        config.apiKey = conn.apiKey;
      }
      const provider = createOpenAICompatible(config);
      return wrapWithThinkingMiddleware(provider.chatModel(conn.modelId));
    }
  }
};
