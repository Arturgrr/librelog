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
// catalog/*.json at 0.6.0, Q8_0, greedy, no timestamps.
const CATALOG_0_6 = "transcribe.cpp v0.6.0 catalog";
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
  "gguf-cohere-transcribe-2": {
    en: wer(3.27, FLEURS, CATALOG_0_6),
    pt: wer(3.54, FLEURS, CATALOG_0_6),
    es: wer(2.92, FLEURS, CATALOG_0_6),
    fr: wer(3.68, FLEURS, CATALOG_0_6),
    de: wer(3.31, FLEURS, CATALOG_0_6),
    it: wer(1.99, FLEURS, CATALOG_0_6),
    nl: wer(4.48, FLEURS, CATALOG_0_6),
    pl: wer(3.72, FLEURS, CATALOG_0_6),
    el: wer(5.32, FLEURS, CATALOG_0_6),
    ar: wer(9.19, FLEURS, CATALOG_0_6),
    ja: cer(3.14, FLEURS, CATALOG_0_6),
    zh: cer(7.63, FLEURS, CATALOG_0_6),
    ko: cer(4.05, FLEURS, CATALOG_0_6),
    vi: wer(4.15, FLEURS, CATALOG_0_6),
  },
  "gguf-cohere-transcribe-2-nano": {
    en: wer(4.05, FLEURS, CATALOG_0_6),
    pt: wer(4.16, FLEURS, CATALOG_0_6),
    es: wer(3.31, FLEURS, CATALOG_0_6),
    fr: wer(4.86, FLEURS, CATALOG_0_6),
    de: wer(4.4, FLEURS, CATALOG_0_6),
    it: wer(2.25, FLEURS, CATALOG_0_6),
    nl: wer(5.38, FLEURS, CATALOG_0_6),
    pl: wer(6.34, FLEURS, CATALOG_0_6),
    el: wer(8.07, FLEURS, CATALOG_0_6),
    ar: wer(10.42, FLEURS, CATALOG_0_6),
    ja: cer(4.57, FLEURS, CATALOG_0_6),
    zh: cer(10.04, FLEURS, CATALOG_0_6),
    ko: cer(4.77, FLEURS, CATALOG_0_6),
    vi: wer(6.71, FLEURS, CATALOG_0_6),
  },
  "gguf-gigaam-multilingual-v2": {
    ru: wer(4.03, FLEURS, CATALOG_0_6),
    en: wer(4.52, FLEURS, CATALOG_0_6),
    kk: wer(4.79, FLEURS, CATALOG_0_6),
    ky: wer(5.9, FLEURS, CATALOG_0_6),
    uz: wer(28.9, FLEURS, CATALOG_0_6),
    be: wer(4.43, FLEURS, CATALOG_0_6),
    fr: wer(4.36, FLEURS, CATALOG_0_6),
    es: wer(2.93, FLEURS, CATALOG_0_6),
    ka: wer(6.51, FLEURS, CATALOG_0_6),
    hy: wer(4.5, FLEURS, CATALOG_0_6),
    ro: wer(4.22, FLEURS, CATALOG_0_6),
    az: wer(6.67, FLEURS, CATALOG_0_6),
    tg: wer(8.0, FLEURS, CATALOG_0_6),
    de: wer(3.87, FLEURS, CATALOG_0_6),
    it: wer(2.04, FLEURS, CATALOG_0_6),
    nl: wer(4.58, FLEURS, CATALOG_0_6),
    pl: wer(4.64, FLEURS, CATALOG_0_6),
    pt: wer(4.44, FLEURS, CATALOG_0_6),
  },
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
