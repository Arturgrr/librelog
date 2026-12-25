import {
  type ChatTransport,
  convertToModelMessages,
  type LanguageModel,
  smoothStream,
  stepCountIs,
  ToolLoopAgent,
  type ToolSet,
} from "ai";

import {
  type SessionContext,
  commands as templateCommands,
} from "@anlg/plugin-template";

import type { ContextRef } from "../context/entities";
import {
  extractContextRefsFromMessages,
  findLastUserMessage,
  getCurrentSessionIdFromMessages,
  orderPromptContextRefs,
} from "../context/refs";
import {
  describeScope,
  isScopeEmpty,
  loadScopeMeetingIds,
  restrictToolsToScope,
} from "../scope/scope";
import { CONTEXT_TEXT_FIELD } from "../tools/context-text";
import type { ChatToolContext } from "../tools/current-session";
import type { AnlgUIMessage } from "../types";
import {
  getMeetingIdsFromSearchOutput,
  hasContextText,
  isRecord,
  isToolOutputPart,
  MAX_TOOL_STEPS,
  MESSAGE_WINDOW_SIZE,
  MESSAGE_WINDOW_THRESHOLD,
  type ToolOutputPart,
} from "./helpers";

export type ResolvedChatContext =
  | { kind: "session"; context: SessionContext }
  | { kind: "text"; text: string };

export class CustomChatTransport implements ChatTransport<AnlgUIMessage> {
  constructor(
    private model: LanguageModel,
    private tools: ToolSet,
    private systemPrompt?: string,
    private resolveContextRef?: (
      ref: ContextRef,
    ) => Promise<ResolvedChatContext | null>,
    /** Text sent before the question that answers it, such as help's docs. */
    private questionContext?: (question: string) => Promise<string | null>,
  ) {}

  private async renderContextBlock(
    contextRefs: ContextRef[],
    cache: Map<string, string | null>,
    currentSessionId?: string,
  ): Promise<string | null> {
    if (!this.resolveContextRef || contextRefs.length === 0) {
      return null;
    }

    const cacheKey = JSON.stringify([contextRefs, currentSessionId ?? null]);
    if (cache.has(cacheKey)) {
      return cache.get(cacheKey) ?? null;
    }

    const seen = new Set<string>();
    const sessionContexts: SessionContext[] = [];
    const textContexts: string[] = [];
    for (const ref of contextRefs) {
      if (seen.has(ref.key)) continue;
      seen.add(ref.key);
      const context = await this.resolveContextRef(ref);
      if (!context) {
        continue;
      }

      if (context.kind === "session") {
        sessionContexts.push(context.context);
      } else if (context.text.trim()) {
        textContexts.push(context.text.trim());
      }
    }

    if (sessionContexts.length === 0 && textContexts.length === 0) {
      cache.set(cacheKey, null);
      return null;
    }

    const blocks: string[] = [];

    if (sessionContexts.length > 0) {
      // Rendered by Rust-side template engine via Tauri plugin
      const rendered = await templateCommands.render({
        contextBlock: {
          contexts: sessionContexts,
          currentSessionId: currentSessionId ?? null,
        },
      });
      if (rendered.status === "ok" && rendered.data.trim()) {
        blocks.push(rendered.data.trim());
      }
    }

    if (textContexts.length > 0) {
      blocks.push(textContexts.join("\n\n"));
    }

    const result = blocks.length > 0 ? blocks.join("\n\n") : null;
    cache.set(cacheKey, result);
    return result;
  }

  private async hydrateMeetingSearchOutput(
    output: unknown,
    cache: Map<string, string | null>,
    allowed: Set<string> | null = null,
  ): Promise<unknown> {
    const sessionIds = getMeetingIdsFromSearchOutput(output).filter(
      (sessionId) => !allowed || allowed.has(sessionId),
    );
    if (sessionIds.length === 0) return output;

    const refs: ContextRef[] = sessionIds.map((sessionId) => ({
      kind: "session" as const,
      key: `session:search:${sessionId}`,
      source: "tool" as const,
      sessionId,
    }));

    const contextText = await this.renderContextBlock(refs, cache);
    if (!contextText) return output;

    return {
      ...(isRecord(output) ? output : {}),
      [CONTEXT_TEXT_FIELD]: contextText,
    };
  }

  private async expandSearchMeetingsOutput(
    part: ToolOutputPart,
    cache: Map<string, string | null>,
    allowed: Set<string> | null,
  ): Promise<ToolOutputPart> {
    let base = part.output;
    if (hasContextText(base)) {
      if (!allowed) return part;
      // Rendered before the question was scoped, so it may hold other
      // meetings.
      const { [CONTEXT_TEXT_FIELD]: _contextText, ...rest } = base as Record<
        string,
        unknown
      >;
      base = rest;
    }

    const output = await this.hydrateMeetingSearchOutput(base, cache, allowed);
    if (output === part.output) return part;

    return {
      ...part,
      output,
    };
  }

  private buildHydratingToolSet(
    cache: Map<string, string | null>,
    baseTools: ToolSet,
  ): ToolSet {
    const meetingSearchTool = baseTools.search_meetings;
    if (!meetingSearchTool || typeof meetingSearchTool !== "object") {
      return baseTools;
    }

    const execute = (
      meetingSearchTool as {
        execute?: (...args: unknown[]) => Promise<unknown>;
      }
    ).execute;
    if (typeof execute !== "function") {
      return baseTools;
    }

    return {
      ...baseTools,
      search_meetings: {
        ...meetingSearchTool,
        execute: async (...args: unknown[]) => {
          const output = await execute(...args);
          if (hasContextText(output)) {
            return output;
          }
          return this.hydrateMeetingSearchOutput(output, cache);
        },
      },
    };
  }

  sendMessages: ChatTransport<AnlgUIMessage>["sendMessages"] = async (
    options,
  ) => {
    const turnStartedAt = Date.now();
    const cache = new Map<string, string | null>();
    const scope = findLastUserMessage(options.messages)?.metadata
      ?.questionScope;
    const allowed =
      scope && !isScopeEmpty(scope) ? await loadScopeMeetingIds(scope) : null;
    const tools = this.buildHydratingToolSet(
      cache,
      allowed ? restrictToolsToScope(this.tools, allowed) : this.tools,
    );

    const sessionInScope = (sessionId: string | undefined) =>
      sessionId !== undefined && (!allowed || allowed.has(sessionId));
    const lastSessionId = getCurrentSessionIdFromMessages(options.messages);
    const currentSessionId = sessionInScope(lastSessionId)
      ? lastSessionId
      : undefined;
    const effectiveContextRefs = orderPromptContextRefs(
      extractContextRefsFromMessages(options.messages).filter(
        (ref) => ref.kind !== "session" || sessionInScope(ref.sessionId),
      ),
      currentSessionId,
    );
    const renderedContextBlock = await this.renderContextBlock(
      effectiveContextRefs,
      cache,
      currentSessionId,
    );

    let lastUserMessageIndex = -1;
    for (let i = options.messages.length - 1; i >= 0; i -= 1) {
      if (options.messages[i]?.role === "user") {
        lastUserMessageIndex = i;
        break;
      }
    }

    const lastUserMessage =
      lastUserMessageIndex >= 0
        ? options.messages[lastUserMessageIndex]
        : undefined;
    const question = (lastUserMessage?.parts ?? [])
      .flatMap((part) => (part.type === "text" ? [part.text] : []))
      .join("\n");
    const answerContext =
      this.questionContext && question.trim()
        ? await this.questionContext(question)
        : null;
    const scopeBlock =
      scope && allowed ? describeScope(scope, allowed.size) : null;
    const effectiveContextBlock =
      [scopeBlock, renderedContextBlock, answerContext]
        .filter(Boolean)
        .join("\n\n") || null;
    const mentionedFolderPaths = [
      ...new Set(
        (lastUserMessage?.metadata?.contextRefs ?? []).flatMap((ref) =>
          ref.kind === "folder" && ref.source === "manual"
            ? [ref.folderId]
            : [],
        ),
      ),
    ];

    const agent = new ToolLoopAgent({
      model: this.model,
      instructions: this.systemPrompt,
      tools,
      experimental_context: {
        currentSessionId,
        mentionedFolderPaths,
        turnStartedAt,
      } satisfies ChatToolContext,
      stopWhen: stepCountIs(MAX_TOOL_STEPS),
      prepareStep: async ({ messages, stepNumber }) => {
        const finalStep = stepNumber >= MAX_TOOL_STEPS - 1;
        const progressReport = finalStep
          ? {
              toolChoice: "none" as const,
              system: [
                this.systemPrompt,
                "This is the final step of this turn. Report verified results and failures. If work remains, explicitly say it is incomplete and offer to continue. Include the original selection/query or series ID, exact destination, completed counts, next unprocessed offset, and any listed but unprocessed IDs so the next turn can resume. Never claim all meetings were moved unless pagination and moves both completed.",
              ]
                .filter(Boolean)
                .join("\n\n"),
            }
          : {};

        if (messages.length > MESSAGE_WINDOW_THRESHOLD) {
          const lastUserIndex = messages
            .map((message) => message.role)
            .lastIndexOf("user");
          // Keep the request and completed batches throughout a multi-step action.
          const start =
            lastUserIndex < 0
              ? 0
              : Math.min(lastUserIndex, messages.length - MESSAGE_WINDOW_SIZE);
          return { ...progressReport, messages: messages.slice(start) };
        }
        return progressReport;
      },
    });

    const messagesWithContext: AnlgUIMessage[] = [];

    for (const [index, msg] of options.messages.entries()) {
      if (msg.role === "user") {
        if (
          !effectiveContextBlock ||
          lastUserMessageIndex === -1 ||
          index !== lastUserMessageIndex
        ) {
          messagesWithContext.push(msg);
          continue;
        }

        messagesWithContext.push({
          ...msg,
          parts: [
            { type: "text" as const, text: `${effectiveContextBlock}\n\n` },
            ...msg.parts,
          ],
        });
      } else if (msg.role === "assistant") {
        const expandedParts = await Promise.all(
          msg.parts.map((part) => {
            if (
              isToolOutputPart(part) &&
              (part.type === "tool-search_meetings" ||
                part.type === "tool-search_sessions")
            ) {
              return this.expandSearchMeetingsOutput(part, cache, allowed);
            }
            return part;
          }),
        );
        messagesWithContext.push({
          ...msg,
          parts: expandedParts as AnlgUIMessage["parts"],
        });
      } else {
        messagesWithContext.push(msg);
      }
    }

    const result = await agent.stream({
      messages: await convertToModelMessages(messagesWithContext, { tools }),
      abortSignal: options.abortSignal,
      // Word chunking emits tokens as they arrive. Line chunking holds the
      // whole reply until a newline, so short chat answers only appear at the end.
      experimental_transform: smoothStream({
        chunking: "word",
      }),
    });

    return result.toUIMessageStream({
      originalMessages: options.messages,
      messageMetadata: ({ part }: { part: { type: string } }) => {
        if (part.type === "start") {
          return { createdAt: Date.now() };
        }
      },
      onError: (error: unknown) => {
        console.error(error);
        if (error instanceof Error) {
          return `${error.name}: ${error.message}`;
        }
        if (isRecord(error) && typeof error.message === "string") {
          return error.message;
        }
        try {
          return JSON.stringify(error);
        } catch {
          return String(error);
        }
      },
    });
  };

  reconnectToStream: ChatTransport<AnlgUIMessage>["reconnectToStream"] =
    async () => {
      return null;
    };
}
