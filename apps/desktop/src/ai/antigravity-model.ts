import { t } from "@lingui/core/macro";
import type { wrapLanguageModel } from "ai";

import { runCliPrompt, UNKNOWN_USAGE } from "./cli-model";

import { ANTIGRAVITY_DEFAULT_MODEL } from "~/settings/ai/shared/list-antigravity";

type LanguageModelV3 = Parameters<typeof wrapLanguageModel>[0]["model"];
type CallOptions = Parameters<LanguageModelV3["doGenerate"]>[0];
type Content = Awaited<
  ReturnType<LanguageModelV3["doGenerate"]>
>["content"][number];

const TIMEOUT_MS = 10 * 60_000;

/**
 * A language model answered by Google's Antigravity command-line tool, signed
 * in with the person's own Google AI plan. The tool takes one text prompt and
 * its own tools are off, so the app's tools (searching meetings in chat) are
 * described in the prompt and called with a JSON reply.
 */
export function createAntigravityModel(modelId: string): LanguageModelV3 {
  const generate = async (options: CallOptions) => {
    const answer = await runCliPrompt(
      {
        provider: "antigravity",
        model: modelId === ANTIGRAVITY_DEFAULT_MODEL ? null : modelId,
        ...antigravityPrompt(options),
        timeoutMs: TIMEOUT_MS,
      },
      options.abortSignal,
    );
    const content = antigravityContent(answer, options);
    const called = content.some(({ type }) => type === "tool-call");
    return {
      content,
      finishReason: called
        ? { unified: "tool-calls" as const, raw: "tool-calls" }
        : { unified: "stop" as const, raw: "stop" },
    };
  };

  return {
    specificationVersion: "v3",
    provider: "antigravity",
    modelId,
    supportedUrls: {},
    doGenerate: async (options) => ({
      ...(await generate(options)),
      usage: UNKNOWN_USAGE,
      warnings: [],
      response: { timestamp: new Date(), modelId },
    }),
    // The tool gives whole replies, so the stream carries one piece.
    doStream: async (options) => ({
      stream: new ReadableStream({
        async start(controller) {
          controller.enqueue({ type: "stream-start", warnings: [] });
          try {
            const { content, finishReason } = await generate(options);
            for (const part of content) {
              if (part.type === "text") {
                const id = crypto.randomUUID();
                controller.enqueue({ type: "text-start", id });
                controller.enqueue({
                  type: "text-delta",
                  id,
                  delta: part.text,
                });
                controller.enqueue({ type: "text-end", id });
              } else if (part.type === "tool-call") {
                controller.enqueue(part);
              }
            }
            controller.enqueue({
              type: "finish",
              usage: UNKNOWN_USAGE,
              finishReason,
            });
          } catch (error) {
            controller.enqueue({ type: "error", error });
          }
          controller.close();
        },
      }),
    }),
  };
}

function functionTools(options: CallOptions) {
  if (options.toolChoice?.type === "none") return [];
  return (options.tools ?? []).flatMap((tool) =>
    tool.type === "function" ? [tool] : [],
  );
}

export function antigravityPrompt(options: CallOptions) {
  const system: string[] = [];
  const turns: Array<{ role: string; text: string }> = [];
  for (const message of options.prompt) {
    if (message.role === "system") {
      system.push(message.content);
      continue;
    }
    const parts: string[] = [];
    for (const part of message.content) {
      if (part.type === "text") {
        parts.push(part.text);
      } else if (part.type === "file") {
        throw new Error(
          t`Google AI through Antigravity reads text only. Remove the attached image or choose another model.`,
        );
      } else if (part.type === "tool-call") {
        parts.push(
          JSON.stringify({
            tool_calls: [{ name: part.toolName, input: part.input }],
          }),
        );
      } else if (part.type === "tool-result") {
        parts.push(
          `Result of ${part.toolName}: ${JSON.stringify(part.output)}`,
        );
      }
    }
    if (parts.length > 0) {
      turns.push({ role: message.role, text: parts.join("\n") });
    }
  }

  const tools = functionTools(options);
  if (tools.length > 0) {
    system.push(
      [
        "You can call these tools, and no others:",
        ...tools.map((tool) =>
          JSON.stringify({
            name: tool.name,
            description: tool.description,
            input_schema: tool.inputSchema,
          }),
        ),
        'To call tools, reply with only this JSON and nothing else: {"tool_calls":[{"name":"<tool>","input":{}}]}. The results arrive in the next message. Otherwise reply normally.',
      ].join("\n"),
    );
  }
  if (options.responseFormat?.type === "json") {
    system.push(
      options.responseFormat.schema
        ? `Reply with only valid JSON matching this JSON Schema:\n${JSON.stringify(options.responseFormat.schema)}`
        : "Reply with only valid JSON.",
    );
  }

  return {
    system: system.join("\n\n"),
    prompt:
      turns.length === 1
        ? turns[0].text
        : turns
            .map(({ role, text }) => `${role.toUpperCase()}:\n${text}`)
            .join("\n\n"),
  };
}

function withoutCodeFence(text: string) {
  return (
    /^\s*```(?:json)?\s*\n([\s\S]*?)\n?```\s*$/.exec(text)?.[1] ?? text
  ).trim();
}

export function antigravityContent(
  answer: string,
  options: CallOptions,
): Content[] {
  const names = new Set(functionTools(options).map(({ name }) => name));
  if (names.size > 0) {
    const calls = parseToolCalls(withoutCodeFence(answer), names);
    if (calls) return calls;
  }
  return [
    {
      type: "text",
      text:
        options.responseFormat?.type === "json"
          ? withoutCodeFence(answer)
          : answer,
    },
  ];
}

function parseToolCalls(
  text: string,
  names: ReadonlySet<string>,
): Content[] | null {
  if (!text.startsWith("{")) return null;
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch {
    return null;
  }
  const calls = (parsed as { tool_calls?: unknown }).tool_calls;
  if (!Array.isArray(calls) || calls.length === 0) return null;
  const content: Content[] = [];
  for (const call of calls as Array<{ name?: unknown; input?: unknown }>) {
    if (typeof call?.name !== "string" || !names.has(call.name)) return null;
    content.push({
      type: "tool-call",
      toolCallId: crypto.randomUUID(),
      toolName: call.name,
      input: JSON.stringify(call.input ?? {}),
    });
  }
  return content;
}
