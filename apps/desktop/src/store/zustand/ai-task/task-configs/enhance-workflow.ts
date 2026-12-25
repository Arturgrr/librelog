import {
  type ImagePart,
  type LanguageModel,
  smoothStream,
  streamText,
  type TextPart,
  type TextStreamPart,
  type ToolSet,
} from "ai";

import {
  type EnhanceUser,
  commands as templateCommands,
} from "@anlg/plugin-template";

import type { TaskArgsMapTransformed, TaskConfig } from ".";
import type { EnhanceImageContext } from "./enhance-images";
import { createEnhanceValidator } from "./enhance-validator";
import { appendPreferredNamesGuidance } from "./preferred-names";

import { appendAboutMe } from "~/ai/about-me";
import type { ModelParameters } from "~/ai/model-parameters";
import { briefSummarySystemPrompt } from "~/services/enhancer/brief-summary";
import {
  formatSummaryDetailGuidance,
  formatSummaryLengthGuidance,
} from "~/services/enhancer/summary-length";
import {
  estimateTokens,
  groupByBudget,
  MIN_PART_TOKENS,
  outputReserveTokens,
  resolveContextWindow,
  splitTranscripts,
} from "~/services/enhancer/summary-parts";
import { normalizeBulletPoints } from "~/store/zustand/ai-task/shared/transform_impl";
import { withEarlyValidationRetry } from "~/store/zustand/ai-task/shared/validate";
import { assertCanonicalTemplateSections } from "~/templates/codec";

const AI_GENERATION_MAX_RETRIES = 4;
const ANTHROPIC_SUMMARY_MAX_OUTPUT_TOKENS = 64_000;
const IMAGE_CONTEXT_NOTE =
  "Attached note images are included as visual context. Use visible text, diagrams, screenshots, and other image content when it materially improves the summary.";

export const enhanceWorkflow: Pick<
  TaskConfig<"enhance">,
  "executeWorkflow" | "transforms"
> = {
  executeWorkflow,
  transforms: [
    normalizeBulletPoints(),
    smoothStream({ delayInMs: 250, chunking: "line" }),
  ],
};

// Anthropic requires max_tokens and the SDK clamps it to known model limits;
// other providers default to the model's own maximum when omitted.
function getSummaryMaxOutputTokens(model: LanguageModel): number | undefined {
  return typeof model !== "string" && model.provider.startsWith("anthropic")
    ? ANTHROPIC_SUMMARY_MAX_OUTPUT_TOKENS
    : undefined;
}

async function* executeWorkflow(params: {
  model: LanguageModel;
  args: TaskArgsMapTransformed["enhance"];
  onProgress: (step: any) => void;
  signal: AbortSignal;
}) {
  const { model, args, onProgress, signal } = params;

  const system = await getSystemPrompt(args);
  const userPrompt = await renderUserPrompt(args);
  const contextWindow = await resolveContextWindow(
    args.llm,
    args.modelParameters,
  );
  const reserve = outputReserveTokens(
    contextWindow,
    args.modelParameters?.maxTokens,
  );
  const available = contextWindow - reserve - estimateTokens(system);

  if (estimateTokens(userPrompt) <= available) {
    yield* generateSummary({
      model,
      args,
      system,
      prompt: finishUserPrompt(userPrompt, args),
      onProgress,
      signal,
    });
    return;
  }

  // Small local models fail or silently drop the start of a long meeting, so
  // its parts are summarized one by one and the summaries merged.
  const partBase: EnhanceUser = {
    session: args.session,
    participants: args.participants,
    template: null,
    transcripts: [],
    preMeetingMemo: "",
    postMeetingMemo: "",
    previousMeeting: null,
  };
  const partOverhead = estimateTokens(
    await renderUserPrompt({ ...partBase, part: { index: 1, total: 1 } }),
  );
  const parts = splitTranscripts(args.transcripts, available - partOverhead);
  let summaries: string[] = [];
  for (const [index, transcripts] of parts.entries()) {
    onProgress({
      type: "summarizing-part",
      part: index + 1,
      total: parts.length,
    });
    summaries.push(
      yield* generatePart({
        model,
        system,
        prompt: await renderUserPrompt({
          ...partBase,
          transcripts,
          part: { index: index + 1, total: parts.length },
        }),
        parameters: args.modelParameters,
        reserve,
        signal,
      }),
    );
  }

  const mergeBudget = Math.max(
    MIN_PART_TOKENS,
    available -
      estimateTokens(
        finishUserPrompt(
          await renderUserPrompt({ ...args, transcripts: [] }),
          args,
        ),
      ),
  );
  while (
    summaries.length > 1 &&
    estimateTokens(summaries.join("\n\n")) > mergeBudget
  ) {
    const groups = groupByBudget(summaries, mergeBudget);
    if (groups.length >= summaries.length) break;
    onProgress({ type: "combining-parts", total: summaries.length });
    const condensed: string[] = [];
    for (const [index, group] of groups.entries()) {
      condensed.push(
        group.length === 1
          ? group[0]
          : yield* generatePart({
              model,
              system,
              prompt: await renderUserPrompt({
                ...partBase,
                partialSummaries: group,
                part: { index: index + 1, total: groups.length },
              }),
              parameters: args.modelParameters,
              reserve,
              signal,
            }),
      );
    }
    summaries = condensed;
  }

  yield* generateSummary({
    model,
    args,
    system,
    prompt: finishUserPrompt(
      await renderUserPrompt({
        ...args,
        transcripts: [],
        partialSummaries: summaries,
      }),
      args,
    ),
    initialStep: { type: "combining-parts", total: parts.length },
    onProgress,
    signal,
  });
}

function finishUserPrompt(
  prompt: string,
  args: TaskArgsMapTransformed["enhance"],
) {
  return withInstruction(
    withLengthGuidance(
      withImageContextNote(prompt, args.imageContext.length),
      args.lengthPolicy,
      args.template?.sections.length ?? 0,
      Boolean(args.formatOverride.trim()),
    ),
    args.instruction,
  );
}

// A part's summary is collected rather than shown; its stream still reports
// activity so the task's stall timeout doesn't fire during long meetings.
async function* generatePart(params: {
  model: LanguageModel;
  system: string;
  prompt: string;
  parameters: ModelParameters | undefined;
  reserve: number;
  signal: AbortSignal;
}): AsyncGenerator<TextStreamPart<ToolSet>, string> {
  const { model, system, prompt, parameters, reserve, signal } = params;
  const result = streamText({
    model,
    system,
    prompt,
    abortSignal: signal,
    maxRetries: AI_GENERATION_MAX_RETRIES,
    temperature: parameters?.temperature,
    topP: parameters?.topP,
    maxOutputTokens: parameters?.maxTokens ?? reserve,
  });
  let text = "";
  for await (const chunk of result.fullStream) {
    if (chunk.type === "error") throw chunk.error;
    if (chunk.type === "text-delta") text += chunk.text;
    yield { type: "raw", rawValue: null };
  }
  return text.trim();
}

async function getSystemPrompt(args: TaskArgsMapTransformed["enhance"]) {
  if (args.brief) {
    return appendPreferredNamesGuidance(
      appendAboutMe(briefSummarySystemPrompt(args.language), args.aboutMe),
      args.dictionaryTerms,
    );
  }

  const result = await templateCommands.render({
    enhanceSystem: {
      language: args.language,
      formatOverride: args.formatOverride,
    },
  });

  if (result.status === "error") {
    throw new Error(result.error);
  }

  const detailGuidance = formatSummaryDetailGuidance(
    Boolean(args.template?.sections.length),
  );

  return appendPreferredNamesGuidance(
    appendAboutMe(
      `${result.data}

# Summary Mode

${detailGuidance}`,
      args.aboutMe,
    ),
    args.dictionaryTerms,
  );
}

async function renderUserPrompt(input: EnhanceUser) {
  const template = input.template
    ? {
        ...input.template,
        sections: assertCanonicalTemplateSections(
          input.template.sections,
          "enhance render template.sections",
        ),
      }
    : null;

  const result = await templateCommands.render({
    enhanceUser: {
      session: input.session,
      participants: input.participants,
      template,
      transcripts: input.transcripts,
      preMeetingMemo: input.preMeetingMemo,
      postMeetingMemo: input.postMeetingMemo,
      previousMeeting: input.previousMeeting,
      part: input.part ?? null,
      partialSummaries: input.partialSummaries ?? [],
    },
  });

  if (result.status === "error") {
    throw new Error(result.error);
  }

  return result.data;
}

async function* generateSummary(params: {
  model: LanguageModel;
  args: TaskArgsMapTransformed["enhance"];
  system: string;
  prompt: string;
  initialStep?: { type: "combining-parts"; total: number };
  onProgress: (step: any) => void;
  signal: AbortSignal;
}) {
  const { model, args, system, prompt, initialStep, onProgress, signal } =
    params;
  const generatingStep = initialStep ?? { type: "generating" };

  onProgress(generatingStep);

  // A one-off instruction may rename or translate the template's sections.
  const validator = createEnhanceValidator(
    args.instruction ? null : args.template,
    {
      overrideTemplateFormatting:
        args.brief === true || Boolean(args.formatOverride.trim()),
    },
  );

  yield* withEarlyValidationRetry(
    (retrySignal, { previousFeedback }) => {
      let enhancedPrompt = prompt;

      if (previousFeedback) {
        enhancedPrompt = `${prompt}

IMPORTANT: Previous attempt failed. ${previousFeedback}`;
      }

      const combinedController = new AbortController();

      const abortFromOuter = () => combinedController.abort();
      const abortFromRetry = () => combinedController.abort();

      signal.addEventListener("abort", abortFromOuter);
      retrySignal.addEventListener("abort", abortFromRetry);

      const result = streamText({
        model,
        system,
        ...createPromptInput(enhancedPrompt, args.imageContext),
        abortSignal: combinedController.signal,
        maxRetries: AI_GENERATION_MAX_RETRIES,
        temperature: args.modelParameters?.temperature,
        topP: args.modelParameters?.topP,
        maxOutputTokens:
          args.modelParameters?.maxTokens ?? getSummaryMaxOutputTokens(model),
      });
      return withCleanup(result.fullStream, () => {
        signal.removeEventListener("abort", abortFromOuter);
        retrySignal.removeEventListener("abort", abortFromRetry);
      });
    },
    validator,
    {
      minChar: 10,
      maxChar: 30,
      maxRetries: 2,
      onRetry: (attempt, feedback) => {
        onProgress({ type: "retrying", attempt, reason: feedback });
      },
      onRetrySuccess: () => {
        onProgress(generatingStep);
      },
      onGiveUp: () => {
        onProgress(generatingStep);
      },
    },
  );
}

async function* withCleanup<T>(
  stream: AsyncIterable<T>,
  cleanup: () => void,
): AsyncIterable<T> {
  try {
    yield* stream;
  } finally {
    cleanup();
  }
}

function withImageContextNote(prompt: string, imageCount: number): string {
  if (imageCount === 0) {
    return prompt;
  }

  return `${prompt}

${IMAGE_CONTEXT_NOTE}`;
}

function withLengthGuidance(
  prompt: string,
  lengthPolicy: TaskArgsMapTransformed["enhance"]["lengthPolicy"],
  templateSectionCount: number,
  customFormat: boolean,
): string {
  const hasTemplateSections = templateSectionCount > 0;
  const guidance = formatSummaryLengthGuidance(lengthPolicy, {
    customFormat,
    hasTemplateSections,
  });
  if (!guidance) return prompt;

  return `${prompt}

${guidance}`;
}

function withInstruction(prompt: string, instruction: string): string {
  if (!instruction) return prompt;

  return `${prompt}

# Instruction for This Summary

The user asked for this when regenerating the summary: ${instruction}

Follow it even where it changes the length, language, tone, or structure asked for above. It never permits inventing information or adding commentary.`;
}

function createPromptInput(
  prompt: string,
  imageContext: EnhanceImageContext[],
):
  | { prompt: string }
  | {
      messages: Array<{ role: "user"; content: Array<TextPart | ImagePart> }>;
    } {
  if (imageContext.length === 0) {
    return { prompt };
  }

  return {
    messages: [
      {
        role: "user",
        content: [
          { type: "text", text: prompt },
          ...imageContext.map(
            (image): ImagePart => ({
              type: "image",
              image: image.base64,
              mediaType: image.mimeType,
            }),
          ),
        ],
      },
    ],
  };
}
