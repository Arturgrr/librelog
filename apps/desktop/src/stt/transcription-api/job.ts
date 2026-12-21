import { t } from "@lingui/core/macro";

import type { RefineOutcome } from "@anlg/plugin-dictation";
import type {
  TranscriptionApiJob,
  TranscriptionApiJobOutcome,
  TranscriptionApiModel,
  TranscriptionApiWord,
} from "@anlg/plugin-local-api";

import { EMPTY_BATCH_TRANSCRIPT_ERROR } from "~/store/zustand/listener/batch";
import { isLocalFileSttModel, isOnDeviceSttModel } from "~/stt/capabilities";

export type ApiConnection = {
  provider: string;
  model: string;
  baseUrl: string;
  apiKey: string;
};

/** How long a job waits for the selected model to finish loading. */
const MODEL_WAIT_MS = 120_000;
const POLL_MS = 250;

export function isOnDeviceConnection(conn: ApiConnection | null) {
  return (
    !!conn &&
    (isOnDeviceSttModel(conn.provider, conn.model) ||
      isLocalFileSttModel(conn.provider, conn.model))
  );
}

/**
 * What the API reports: the selected model when it runs on this computer,
 * whether or not it is loaded yet, and nothing for a cloud provider.
 */
export function apiModel(
  provider: string | undefined,
  model: string | undefined,
  ready: boolean,
): TranscriptionApiModel | null {
  if (!provider || !model) return null;
  if (
    !isOnDeviceSttModel(provider, model) &&
    !isLocalFileSttModel(provider, model)
  )
    return null;
  return { id: model, provider, ready };
}

/** Word texts carry their own spacing, as the models return them. */
function joinWords(words: { text: string }[]) {
  return words
    .map((word) => word.text)
    .join("")
    .replace(/\s+/gu, " ")
    .trim();
}

function wait(ms: number, signal: AbortSignal) {
  return new Promise<void>((resolve, reject) => {
    const timer = setTimeout(resolve, ms);
    signal.addEventListener(
      "abort",
      () => {
        clearTimeout(timer);
        reject(signal.reason);
      },
      { once: true },
    );
  });
}

function failed(code: string, message: string): TranscriptionApiJobOutcome {
  return { type: "failed", code, message };
}

/** The processed text, and how processing went when it kept the words as heard. */
function processedText(outcome: RefineOutcome, raw: string, cleanup: boolean) {
  switch (outcome.type) {
    case "cleaned":
    case "rewritten":
      return { text: outcome.text, outcome: outcome.type, reason: null };
    case "raw":
    case "rewriteFailed":
      return {
        text: outcome.text,
        outcome: outcome.type,
        // Rules alone never clean up, so that is no reason worth reporting.
        reason:
          !cleanup && outcome.reason === "cleanupOff" ? null : outcome.reason,
      };
    case "empty":
      return { text: "", outcome: outcome.type, reason: null };
    case "cancelled":
      throw new DOMException("Cancelled", "AbortError");
    default:
      return { text: raw, outcome: "raw", reason: "failed" };
  }
}

/**
 * Runs one job from the local transcription API: it waits for dictation to
 * finish, so a person dictating always goes first, transcribes the file with
 * the selected on-device model as dictation does, and processes the text with
 * dictation's rules, and its AI cleanup, only when the caller asked for them.
 * Nothing is typed, copied or saved to History.
 */
export async function runTranscriptionApiJob(
  job: TranscriptionApiJob,
  {
    connection,
    dictating,
    transcribe,
    refine,
    signal,
  }: {
    connection: () => {
      conn: ApiConnection | null;
      provider?: string;
      model?: string;
    };
    dictating: () => boolean;
    transcribe: (
      filePath: string,
      options: ApiConnection & { languages?: string[]; signal: AbortSignal },
    ) => Promise<{
      words: TranscriptionApiWord[];
      model: string;
      languages: string[];
    }>;
    refine: (
      text: string,
      cleanup: boolean,
      signal: AbortSignal,
    ) => Promise<RefineOutcome>;
    signal: AbortSignal;
  },
): Promise<TranscriptionApiJobOutcome> {
  try {
    while (dictating()) await wait(POLL_MS, signal);

    // A text to process needs no transcription model, only the processing.
    if (job.text != null) {
      const raw = job.text;
      const cleanup = job.processing === "cleanup";
      const processed =
        job.processing === "none"
          ? { text: raw, outcome: null, reason: null }
          : processedText(await refine(raw, cleanup, signal), raw, cleanup);
      return {
        type: "done",
        text: processed.text,
        rawText: raw,
        words: [],
        language: job.language,
        model: "",
        processingOutcome: processed.outcome,
        processingReason: processed.reason,
      };
    }

    const waitUntil = Date.now() + MODEL_WAIT_MS;
    let conn: ApiConnection | null = null;
    for (;;) {
      const current = connection();
      if (!apiModel(current.provider, current.model, false))
        return failed(
          "no_local_model",
          t`Choose an on-device transcription model in Librelog's settings to use the local API.`,
        );
      if (isOnDeviceConnection(current.conn)) {
        conn = current.conn;
        break;
      }
      if (Date.now() > waitUntil)
        return failed(
          "model_unavailable",
          t`The on-device transcription model isn't ready. Check that it is downloaded in Librelog's settings.`,
        );
      await wait(POLL_MS, signal);
    }

    let words: TranscriptionApiWord[] = [];
    let model = conn!.model;
    let languages = job.language ? [job.language] : [];
    try {
      const transcribed = await transcribe(job.filePath, {
        ...conn!,
        languages: job.language ? [job.language] : undefined,
        signal,
      });
      ({ words, model, languages } = transcribed);
    } catch (error) {
      signal.throwIfAborted();
      if (
        !(error instanceof Error) ||
        error.message !== EMPTY_BATCH_TRANSCRIPT_ERROR
      )
        throw error;
    }
    const raw = joinWords(words);
    const language =
      job.language ?? (languages.length === 1 ? languages[0]! : null);
    if (job.processing === "none" || !raw) {
      return {
        type: "done",
        text: raw,
        rawText: raw,
        words,
        language,
        model,
        processingOutcome: null,
        processingReason: null,
      };
    }

    const cleanup = job.processing === "cleanup";
    const processed = processedText(
      await refine(raw, cleanup, signal),
      raw,
      cleanup,
    );
    return {
      type: "done",
      text: processed.text,
      rawText: raw,
      words,
      language,
      model,
      processingOutcome: processed.outcome,
      processingReason: processed.reason,
    };
  } catch (error) {
    if (signal.aborted) return failed("cancelled", t`Transcription cancelled.`);
    return failed(
      "transcription_failed",
      error instanceof Error ? error.message : String(error),
    );
  }
}
