import type { SttModelEntry } from "./catalog";
import {
  catalogLanguageCode,
  modelCoversLanguages,
} from "./on-device-recommendation";

export type BenchmarkRecord = {
  metric: "wer" | "cer";
  /** In percent. */
  value: number;
  dataset: string;
  source: string;
};

const FLEURS = "FLEURS test";
const LIBRISPEECH = "LibriSpeech test-clean";
// Hex's model benchmarks (src/transcription/model_benchmarks.rs, MIT,
// Copyright (c) 2026 Christopher Langton): its own runs of transcribe.cpp's
// WER harness at 7045d1c over the full test splits, greedy, no timestamps.
const HEX_RUN = "Hex · transcribe.cpp WER harness 7045d1c";
const MANDARIN_RECORD = "transcribe.cpp benchmark record 7045d1c";
const ULTRA_CARD = "transcribe.cpp conversion benchmark 021aa17d";
// The figures on-device-recommendation.ts ranks Hindi by.
const CATALOG = "transcribe.cpp v0.4.1 catalog";
const KB_CARD = "KB-Whisper Medium model card";

const wer = (value: number, dataset: string, source: string) =>
  ({ metric: "wer", value, dataset, source }) as const;
const cer = (value: number, dataset: string, source: string) =>
  ({ metric: "cer", value, dataset, source }) as const;

// Only for the models Librelog offers, by catalog language code.
const RECORDS: Record<string, Record<string, BenchmarkRecord>> = {
  "gguf-whisper-large-v3-turbo": {
    en: wer(4.38, FLEURS, HEX_RUN),
    ru: wer(5.36, FLEURS, HEX_RUN),
    no: wer(8.94, FLEURS, HEX_RUN),
    he: wer(29.69, FLEURS, HEX_RUN),
    ja: cer(5.02, FLEURS, HEX_RUN),
  },
  "gguf-parakeet-tdt-0.6b-v3": {
    en: wer(4.88, FLEURS, HEX_RUN),
    ru: wer(6.52, FLEURS, HEX_RUN),
    fr: wer(5.35, FLEURS, HEX_RUN),
    de: wer(5.17, FLEURS, HEX_RUN),
    es: wer(3.78, FLEURS, HEX_RUN),
    pt: wer(4.91, FLEURS, HEX_RUN),
    it: wer(3.06, FLEURS, HEX_RUN),
  },
  "gguf-cohere-transcribe": { en: wer(5.08, FLEURS, HEX_RUN) },
  "gguf-qwen3-asr-0.6b": {
    zh: cer(7.57, FLEURS, MANDARIN_RECORD),
    hi: wer(12.7, FLEURS, CATALOG),
  },
  "gguf-gigaam-v3": { ru: wer(5.37, FLEURS, HEX_RUN) },
  "gguf-nb-whisper-medium": { no: wer(6.68, FLEURS, HEX_RUN) },
  "gguf-ivrit-whisper-large-v3-turbo": { he: wer(18.45, FLEURS, HEX_RUN) },
  "gguf-nemotron-3.5-asr": {
    en: wer(7.91, FLEURS, HEX_RUN),
    de: wer(10.39, FLEURS, HEX_RUN),
    hi: wer(8.6, FLEURS, CATALOG),
  },
  "gguf-parakeet-ultra": { en: wer(1.8, LIBRISPEECH, ULTRA_CARD) },
  "gguf-kb-whisper-medium": { sv: wer(6.6, FLEURS, KB_CARD) },
  "gguf-granite-speech-5.0": {
    en: wer(4.77, FLEURS, HEX_RUN),
    fr: wer(7.08, FLEURS, HEX_RUN),
    de: wer(5.51, FLEURS, HEX_RUN),
    es: wer(4.69, FLEURS, HEX_RUN),
    pt: wer(8.21, FLEURS, HEX_RUN),
    it: wer(4.24, FLEURS, HEX_RUN),
    ja: cer(5.04, FLEURS, HEX_RUN),
  },
};

export function benchmarkFor(model: string, language: string | undefined) {
  if (!language) return null;
  return RECORDS[model]?.[catalogLanguageCode(language)] ?? null;
}

const COLUMNS = 3;

/**
 * The models to compare side by side for the spoken languages: the one in
 * use first, then the ranked models that transcribe every language, at most
 * three. `bestErrors` is the column with the one lowest error rate among
 * those measured the same way as the first measured column, else null.
 */
export function compareModels(
  ranked: readonly SttModelEntry[],
  languages: readonly string[],
  inUse: string | undefined,
) {
  const pinned = ranked.find((model) => model.id === inUse);
  const columns = [
    ...(pinned ? [pinned] : []),
    ...ranked.filter(
      (model) =>
        model !== pinned &&
        !model.isDeprecated &&
        modelCoversLanguages(model.languages ?? [], languages),
    ),
  ].slice(0, COLUMNS);
  const records = columns.map((model) => benchmarkFor(model.id, languages[0]));
  const reference = records.find((record) => record !== null);
  const comparable = records.map((record) =>
    record &&
    reference &&
    record.metric === reference.metric &&
    record.dataset === reference.dataset
      ? record.value
      : null,
  );
  const measured = comparable.filter(
    (value): value is number => value !== null,
  );
  const lowest = Math.min(...measured);
  const best = comparable.flatMap((value, index) =>
    value === lowest ? [index] : [],
  );
  return {
    columns,
    records,
    bestErrors: measured.length > 1 && best.length === 1 ? best[0] : null,
  };
}
