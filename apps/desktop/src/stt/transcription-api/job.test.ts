import { expect, test, vi } from "vitest";

import type { RefineOutcome } from "@anlg/plugin-dictation";
import type { TranscriptionApiJob } from "@anlg/plugin-local-api";

import { runTranscriptionApiJob } from "./job";

const LOCAL = {
  provider: "gguf",
  model: "gguf-whisper-large-v3-turbo",
  baseUrl: "http://127.0.0.1:5000/v1",
  apiKey: "",
};

const job = (processing: TranscriptionApiJob["processing"]) => ({
  id: "job",
  filePath: "/tmp/clip.wav",
  language: null,
  processing,
});

function deps({
  conn = LOCAL as typeof LOCAL | null,
  provider = LOCAL.provider,
  model = LOCAL.model,
  dictating = (): boolean => false,
} = {}) {
  // Rules capitalize; cleanup, only with its model, also adds a comma.
  const refine = vi.fn(
    async (text: string, cleanup: boolean): Promise<RefineOutcome> =>
      cleanup
        ? { type: "cleaned", text: "Hello, world." }
        : { type: "raw", text: `H${text.slice(1)}`, reason: "cleanupOff" },
  );
  return {
    connection: () => ({ conn, provider, model }),
    dictating,
    transcribe: async () => ({
      words: [
        { text: " hello", startMs: 0, endMs: 400 },
        { text: " world.", startMs: 450, endMs: 900 },
      ],
      model: LOCAL.model,
      languages: ["en"],
    }),
    refine,
    signal: new AbortController().signal,
  };
}

test("each processing mode returns the words as heard and the text it asked for", async () => {
  const none = await runTranscriptionApiJob(job("none"), deps());
  expect(none).toMatchObject({
    type: "done",
    text: "hello world.",
    rawText: "hello world.",
    language: "en",
    processingOutcome: null,
  });

  const rules = await runTranscriptionApiJob(job("rules"), deps());
  expect(rules).toMatchObject({
    text: "Hello world.",
    rawText: "hello world.",
    processingOutcome: "raw",
    processingReason: null,
  });

  const cleanup = await runTranscriptionApiJob(job("cleanup"), deps());
  expect(cleanup).toMatchObject({
    text: "Hello, world.",
    processingOutcome: "cleaned",
  });
  expect(cleanup.type === "done" && cleanup.words).toHaveLength(2);
});

test("a cloud model is refused, and a job waits while someone dictates", async () => {
  const cloud = await runTranscriptionApiJob(
    job("none"),
    deps({ conn: null, provider: "deepgram", model: "nova-3" }),
  );
  expect(cloud).toMatchObject({ type: "failed", code: "no_local_model" });

  vi.useFakeTimers();
  let dictating = true;
  const waiting = runTranscriptionApiJob(
    job("none"),
    deps({ dictating: () => dictating }),
  );
  let settled = false;
  void waiting.then(() => (settled = true));
  await vi.advanceTimersByTimeAsync(2_000);
  expect(settled).toBe(false);
  dictating = false;
  await vi.advanceTimersByTimeAsync(500);
  expect(await waiting).toMatchObject({ type: "done" });
  vi.useRealTimers();
});

test("a text job is processed without a transcription model", async () => {
  const outcome = await runTranscriptionApiJob(
    { ...job("cleanup"), filePath: "", text: "hello world" },
    deps({ conn: null, provider: "", model: "" }),
  );
  expect(outcome).toMatchObject({
    type: "done",
    text: "Hello, world.",
    rawText: "hello world",
    processingOutcome: "cleaned",
  });
});
