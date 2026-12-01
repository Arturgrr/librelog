import { t } from "@lingui/core/macro";
import type { wrapLanguageModel } from "ai";

import { commands as agentCommands } from "@anlg/plugin-agent";

type LanguageModelV3 = Parameters<typeof wrapLanguageModel>[0]["model"];
type CallOptions = Parameters<LanguageModelV3["doGenerate"]>[0];

/** The cleanup provider that answers with a command-line tool on this computer. */
export const LOCAL_CLI_PROVIDER = "local_cli";

/**
 * The tools offered, each as `tool` or `tool/model`. Their own sign-in pays
 * for them, so they need no API key here.
 */
export const LOCAL_CLI_MODELS = ["claude/haiku", "claude", "codex"] as const;

// The longest a call may run when its caller doesn't stop it sooner: aborting
// the call, as the cleanup deadline does, stops the tool at once.
const TIMEOUT_MS = 30_000;

export function localCliModelLabel(id: string) {
  switch (id) {
    case "claude/haiku":
      return t`Claude Code, Haiku (claude -p)`;
    case "claude":
      return t`Claude Code (claude -p)`;
    case "codex":
      return t`Codex (codex exec)`;
    default:
      return id;
  }
}

/** The system and user text of a call, which the tools take as plain text. */
export function cliPrompt(options: CallOptions) {
  const system: string[] = [];
  const prompt: string[] = [];
  for (const message of options.prompt) {
    if (message.role === "system") {
      system.push(message.content);
      continue;
    }
    for (const part of message.content) {
      if (part.type === "text") prompt.push(part.text);
    }
  }
  return { system: system.join("\n\n"), prompt: prompt.join("\n\n") };
}

/**
 * A language model answered by `claude -p` or `codex exec` on this computer,
 * signed in with the person's own subscription. Text only, for dictation
 * cleanup.
 */
export function createLocalCliModel(
  modelId: string,
  timeoutMs = TIMEOUT_MS,
): LanguageModelV3 {
  const [tool, model] = modelId.split("/");
  const generate = async (options: CallOptions) => {
    const signal = options.abortSignal;
    signal?.throwIfAborted();
    const { system, prompt } = cliPrompt(options);
    const requestId = crypto.randomUUID();
    const answer = agentCommands.runPrompt({
      provider: tool === "codex" ? "codex" : "claude",
      model: model ?? null,
      system,
      prompt,
      timeoutMs,
      requestId,
    });
    let onAbort = () => {};
    const aborted = new Promise<never>((_, reject) => {
      onAbort = () => {
        void agentCommands.cancelPrompt(requestId);
        reject(signal?.reason);
      };
      signal?.addEventListener("abort", onAbort, { once: true });
    });
    try {
      const result = await Promise.race([answer, aborted]);
      if (result.status === "error") throw new Error(result.error);
      return result.data;
    } finally {
      signal?.removeEventListener("abort", onAbort);
    }
  };
  const usage = {
    inputTokens: {
      total: undefined,
      noCache: undefined,
      cacheRead: undefined,
      cacheWrite: undefined,
    },
    outputTokens: { total: undefined, text: undefined, reasoning: undefined },
  };

  return {
    specificationVersion: "v3",
    provider: LOCAL_CLI_PROVIDER,
    modelId,
    supportedUrls: {},
    doGenerate: async (options) => {
      const text = await generate(options);
      return {
        content: [{ type: "text", text }],
        finishReason: { unified: "stop", raw: "stop" },
        usage,
        warnings: [],
        response: { timestamp: new Date(), modelId },
      };
    },
    doStream: async () => {
      throw new Error(t`This command-line tool can only answer whole replies.`);
    },
  };
}
