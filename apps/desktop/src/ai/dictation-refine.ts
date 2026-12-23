import { generateText, type LanguageModel } from "ai";

import {
  commands,
  type ModelReply,
  type PendingRefinement,
  type RefineOutcome,
  type RefineRequest,
} from "@anlg/plugin-dictation";

import { cleanupOnlyRequests, isCleanupOnlyModel } from "./cleanup-only-model";

/**
 * Cleans up a finished dictation, or edits the selection by voice, through the one model given:
 * the person's dictation cleanup model or selected AI model, with its own credentials and auth
 * fetch. The rules for
 * whether a call happens, what it says, its deadline and which reply may be typed live in
 * `dictation-core`; this only makes the call. It always resolves: a failure types the raw words
 * for cleanup and nothing for an edit, and there is never a second route. Cancellation wins at
 * once, even while the rules or the model are still answering.
 */
export async function refineDictation({
  model,
  instructionModel = null,
  request,
  signal,
  onModelError,
}: {
  model: LanguageModel | null;
  /**
   * Takes over from a `model` trained only for cleanup when the dictation asks for something
   * else, such as a rewrite; without one, the words are typed as said.
   */
  instructionModel?: LanguageModel | null;
  request: RefineRequest;
  signal?: AbortSignal;
  /** Hears why the model call failed, which the outcome only names as failed. */
  onModelError?: (error: unknown) => void;
}): Promise<RefineOutcome> {
  if (signal?.aborted) return { type: "cancelled" };
  // `refine` never rejects, so only the cancellation lands in `catch`.
  return until(
    refine(model, instructionModel, request, signal, onModelError),
    signal,
  ).catch((): RefineOutcome => ({ type: "cancelled" }));
}

async function refine(
  model: LanguageModel | null,
  instructionModel: LanguageModel | null,
  request: RefineRequest,
  signal: AbortSignal | undefined,
  onModelError: ((error: unknown) => void) | undefined,
): Promise<RefineOutcome> {
  const unreachable = fallbackFor(request);
  let plan;
  try {
    plan = await commands.prepareDictationRefinement({
      ...request,
      modelReady: request.modelReady && model !== null,
    });
  } catch {
    return unreachable;
  }
  if (signal?.aborted) return { type: "cancelled" };
  if (plan.type === "done") return plan.outcome;
  if (!model) return unreachable;

  const { deadlineMs } = plan.call;
  if (typeof model !== "string" && isCleanupOnlyModel(model.modelId)) {
    if (plan.pending.kind !== "cleanup") {
      const reply: ModelReply = instructionModel
        ? await ask(instructionModel, plan.call, signal, onModelError)
        : { type: "failed" };
      return resolve(plan.pending, reply, unreachable);
    }
    const { system, prompts } = cleanupOnlyRequests({
      text: plan.pending.raw,
      terms: request.terms,
      languages: request.style?.languages ?? [],
    });
    const parts: string[] = [];
    const startedAt = Date.now();
    for (const prompt of prompts) {
      const left = Math.max(0, deadlineMs - (Date.now() - startedAt));
      const reply = await ask(
        model,
        { system, prompt, deadlineMs: left, temperature: 0 },
        signal,
        onModelError,
      );
      if (reply.type !== "text") {
        return resolve(plan.pending, reply, unreachable);
      }
      // A part that was all fillers comes back empty.
      if (reply.text.trim()) parts.push(reply.text.trim());
    }
    const text = parts.join(" ");
    return resolve(plan.pending, { type: "text", text }, unreachable);
  }

  const reply = await ask(model, plan.call, signal, onModelError);
  return resolve(plan.pending, reply, unreachable);
}

async function ask(
  model: LanguageModel,
  call: {
    system: string;
    prompt: string;
    deadlineMs: number;
    temperature?: number;
  },
  signal: AbortSignal | undefined,
  onModelError: ((error: unknown) => void) | undefined,
): Promise<ModelReply> {
  if (signal?.aborted) return { type: "cancelled" };
  const deadline = new AbortController();
  const timer = setTimeout(() => deadline.abort(), call.deadlineMs);
  const stop = signal
    ? AbortSignal.any([signal, deadline.signal])
    : deadline.signal;
  let reply: ModelReply;
  try {
    // A provider may keep going after it's told to stop (a native model can wait on its own
    // cancellation), so the deadline doesn't wait for it to agree.
    const result = await until(
      generateText({
        model,
        system: call.system,
        prompt: call.prompt,
        temperature: call.temperature,
        // A retry would run past the deadline that decides between this and the raw words.
        maxRetries: 0,
        abortSignal: stop,
      }),
      stop,
    );
    reply = { type: "text", text: result.text };
  } catch (error) {
    reply = { type: "failed" };
    if (!stop.aborted) onModelError?.(error);
  } finally {
    clearTimeout(timer);
  }
  // An answer that arrives once the call was stopped no longer counts.
  if (signal?.aborted) return { type: "cancelled" };
  if (deadline.signal.aborted) return { type: "timedOut" };
  return reply;
}

async function resolve(
  pending: PendingRefinement,
  reply: ModelReply,
  unreachable: RefineOutcome,
): Promise<RefineOutcome> {
  if (reply.type === "cancelled") return { type: "cancelled" };
  try {
    return await commands.resolveDictationRefinement(pending, reply);
  } catch {
    return unreachable;
  }
}

/**
 * Settles with `work`, or rejects as soon as `signal` aborts. Whatever `work` does later is
 * dropped, and the listener goes with whichever comes first.
 */
function until<T>(
  work: Promise<T>,
  signal: AbortSignal | undefined,
): Promise<T> {
  if (!signal) return work;
  return new Promise<T>((settle, fail) => {
    const stop = () => fail(signal.reason);
    signal.addEventListener("abort", stop, { once: true });
    void work
      .then(settle, fail)
      .finally(() => signal.removeEventListener("abort", stop));
    if (signal.aborted) stop();
  });
}

/**
 * What to type when the rules themselves can't be reached: the words as heard (without saved
 * replacements, which need the rules), and never anything over a selection.
 */
function fallbackFor(request: RefineRequest): RefineOutcome {
  const text = request.text.trim();
  if (request.selection) return { type: "editFailed", reason: "failed" };
  if (!text) return { type: "empty" };
  return { type: "raw", text, reason: "failed" };
}
