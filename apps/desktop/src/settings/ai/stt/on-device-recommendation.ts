export type OnDeviceModelCandidate = {
  id: string;
  recommendedMemoryBytes: number;
};

export function recommendOnDeviceModel(
  models: readonly OnDeviceModelCandidate[],
  totalMemoryBytes?: number | null,
) {
  if (models.length === 0) {
    return null;
  }

  const memoryBytes =
    totalMemoryBytes && Number.isFinite(totalMemoryBytes)
      ? totalMemoryBytes
      : 0;
  const fittingModels = models.filter(
    (model) => model.recommendedMemoryBytes <= memoryBytes,
  );
  const candidates = fittingModels.length > 0 ? fittingModels : models;

  return candidates.reduce((recommended, model) => {
    if (fittingModels.length > 0) {
      return model.recommendedMemoryBytes > recommended.recommendedMemoryBytes
        ? model
        : recommended;
    }

    return model.recommendedMemoryBytes < recommended.recommendedMemoryBytes
      ? model
      : recommended;
  }).id;
}

const WHISPER_TURBO = "gguf-whisper-large-v3-turbo";
const PARAKEET_V3 = "gguf-parakeet-tdt-0.6b-v3";
const QWEN3_ASR = "gguf-qwen3-asr-0.6b";
const COHERE = "gguf-cohere-transcribe";
const COHERE_2 = "gguf-cohere-transcribe-2";
const COHERE_2_NANO = "gguf-cohere-transcribe-2-nano";
const GIGAAM = "gguf-gigaam-v3";
const GIGAAM_MULTILINGUAL = "gguf-gigaam-multilingual-v2";
const NB_WHISPER = "gguf-nb-whisper-medium";
const IVRIT_WHISPER = "gguf-ivrit-whisper-large-v3-turbo";
const NEMOTRON = "gguf-nemotron-3.5-asr";
const KB_WHISPER = "gguf-kb-whisper-medium";
const WHISPER_SMALL = "gguf-whisper-small";
const VOXTRAL = "gguf-voxtral-mini-3b";
const CANARY_1B = "gguf-canary-1b-v2";

// Hex's picks per spoken language (src/transcription/models.rs), best first,
// without the models Librelog does not offer (Parakeet Unified English and
// SenseVoice Small). Word timing keeps speaker separation after meetings
// precise, so where a pick has no timestamps, a model with word timing for
// that language leads instead when its FLEURS error rate in the transcribe.cpp
// v0.4.1 catalog is lower or within about one point; otherwise the more
// accurate model stays first. That puts Parakeet TDT v3 first for English
// (4.8% WER against Cohere's 5.1%) and Nemotron 3.5 for Hindi (8.6% against
// Qwen3-ASR's 12.7%); Chinese, Korean, Vietnamese and Greek keep their picks.
// Swedish leads with KB-Whisper Medium, at 6.6% WER on FLEURS Swedish in
// KBLab's model card.
//
// Cohere Transcribe 2 and GigaAM Multilingual follow the same rule by the
// transcribe.cpp 0.6.0 catalog (FLEURS, Q8_0). Cohere 2 leads Greek (5.3%
// against 9.0%), Vietnamese (4.2% against 9.3%), Arabic (9.2% against 15.5%),
// Japanese, Korean and Chinese, with word timing; Parakeet v3 stays first for
// European languages, a third of the size and faster. GigaAM Multilingual
// leads Russian (4.0% against 5.4%), Romanian (4.2% against 10.9%) and the
// languages where Whisper's error rates run from 21% to over 100%.
const GGUF_CHOICES_BY_LANGUAGE = new Map<string, readonly string[]>([
  ["en", [PARAKEET_V3, WHISPER_TURBO]],
  ["zh", [COHERE_2, QWEN3_ASR, WHISPER_TURBO]],
  ["yue", [QWEN3_ASR, WHISPER_TURBO]],
  ["ko", [COHERE_2, QWEN3_ASR, WHISPER_TURBO]],
  ["ja", [COHERE_2, WHISPER_TURBO]],
  ["el", [COHERE_2, COHERE, WHISPER_TURBO]],
  ["fi", [WHISPER_TURBO, PARAKEET_V3]],
  ["sv", [KB_WHISPER, WHISPER_TURBO, PARAKEET_V3]],
  ["da", [WHISPER_TURBO, PARAKEET_V3]],
  ["mt", [PARAKEET_V3]],
  ["ar", [COHERE_2, COHERE, WHISPER_TURBO]],
  ["tr", [WHISPER_TURBO]],
  ["ms", [WHISPER_TURBO]],
  ["tl", [WHISPER_TURBO]],
  ["fa", [WHISPER_TURBO]],
  ["mk", [WHISPER_TURBO]],
  ["he", [IVRIT_WHISPER, WHISPER_TURBO]],
  ["ru", [GIGAAM_MULTILINGUAL, GIGAAM, WHISPER_TURBO]],
  ["no", [NB_WHISPER, WHISPER_TURBO]],
  ["vi", [COHERE_2, QWEN3_ASR, COHERE, WHISPER_TURBO]],
  ["hi", [NEMOTRON, QWEN3_ASR, WHISPER_TURBO]],
  ["ro", [GIGAAM_MULTILINGUAL, WHISPER_TURBO, PARAKEET_V3]],
  ...["az", "ba", "be", "hy", "ka", "kk", "ky", "tg", "tk", "tt", "uz"].map(
    (code) => [code, [GIGAAM_MULTILINGUAL, WHISPER_TURBO]] as const,
  ),
]);

type LanguageModelCandidate = { id: string; languages: readonly string[] };

// Ranking only: whether a model can transcribe the languages is answered by
// the transcription plugin from the same catalog. These are the spellings
// that differ between Settings and the catalog, as the plugin maps them.
const CATALOG_LANGUAGE_ALIASES = new Map([
  ["nb", "no"],
  ["fil", "tl"],
]);

export function catalogLanguageCode(language: string) {
  const code = language.split(/[-_]/)[0]?.toLowerCase() ?? "";
  return CATALOG_LANGUAGE_ALIASES.get(code) ?? code;
}

export function modelCoversLanguages(
  modelLanguages: readonly string[],
  languages: readonly string[],
) {
  if (modelLanguages.includes("*")) {
    return true;
  }

  const covered = new Set(modelLanguages.map(catalogLanguageCode));
  return languages.every((language) =>
    covered.has(catalogLanguageCode(language)),
  );
}

// Without a usable GPU these picks are too slow to keep up with speech: Whisper
// large-v3-turbo's encoder is the large one, and Cohere Transcribe, Voxtral
// and Canary 1B are 1-3B models. Whisper Small (244M) stands in for the
// turbo, as it covers the same languages, and Cohere 2 Nano for its larger
// version, in under a third of its time; the others leave the picks, so a
// lighter pick for the language leads. Fine-tunes stay: they are the only
// good model for their language.
const CPU_SUBSTITUTES = new Map<string, string | null>([
  [WHISPER_TURBO, WHISPER_SMALL],
  [COHERE, null],
  [COHERE_2, COHERE_2_NANO],
  [VOXTRAL, null],
  [CANARY_1B, null],
]);

function forCpu(choices: readonly string[]) {
  const light = choices.flatMap((id) => {
    const substitute = CPU_SUBSTITUTES.get(id);
    if (substitute === undefined) return [id];
    return substitute === null ? [] : [substitute];
  });
  return [...new Set(light)];
}

function choicesForLanguage(
  language: string | undefined,
  models: readonly LanguageModelCandidate[],
) {
  if (!language) {
    return [WHISPER_TURBO, QWEN3_ASR];
  }

  const code = catalogLanguageCode(language);
  const listed = GGUF_CHOICES_BY_LANGUAGE.get(code);
  if (listed) {
    return listed;
  }

  const speaks = (id: string) =>
    models.some(
      (model) =>
        model.id === id && modelCoversLanguages(model.languages, [code]),
    );
  if (speaks(PARAKEET_V3)) {
    return [PARAKEET_V3, WHISPER_TURBO];
  }
  if (speaks(QWEN3_ASR)) {
    return [QWEN3_ASR, WHISPER_TURBO];
  }
  return [WHISPER_TURBO];
}

/// Orders downloadable models for the spoken languages, the first language
/// leading: its picks that cover every language, then the other models that
/// cover them, then the rest. Models missing from the catalog are skipped.
/// With `cpu`, transcription has no usable GPU, so the picks are the lighter
/// models that keep up on a CPU.
export function rankModelsForLanguages(
  models: readonly LanguageModelCandidate[],
  languages: readonly string[],
  { cpu = false }: { cpu?: boolean } = {},
) {
  const coversAll = (model: LanguageModelCandidate) =>
    modelCoversLanguages(model.languages, languages);
  const choices = choicesForLanguage(languages[0], models);
  const picks = (cpu ? forCpu(choices) : choices).flatMap((id) =>
    models.filter((model) => model.id === id && coversAll(model)),
  );
  const others = models.filter((model) => !picks.includes(model));

  return {
    recommended: picks[0]?.id ?? null,
    order: [
      ...picks,
      ...others.filter(coversAll),
      ...others.filter((model) => !coversAll(model)),
    ].map((model) => model.id),
  };
}

/**
 * The model to use among the `downloaded` ones: the best pick for the
 * languages, else `current` while it covers them, else any that does.
 */
export function pickModelForLanguages(
  downloaded: readonly LanguageModelCandidate[],
  languages: readonly string[],
  { cpu = false, current }: { cpu?: boolean; current?: string } = {},
) {
  const { recommended, order } = rankModelsForLanguages(downloaded, languages, {
    cpu,
  });
  if (recommended) return recommended;
  const covering = order.filter((id) =>
    downloaded.some(
      (model) =>
        model.id === id && modelCoversLanguages(model.languages, languages),
    ),
  );
  return covering.find((id) => id === current) ?? covering[0] ?? null;
}

export type SttDeviceCandidate = { kind: "gpu" | "cpu"; failed: boolean };

/// Whether on-device transcription runs on the CPU: it was chosen, there is
/// no GPU, or Auto sets aside every GPU because each failed before. Unknown
/// devices count as a GPU, so the recommendations only change once known.
export function transcribesOnCpu(
  devices: readonly SttDeviceCandidate[] | undefined,
  preference: string,
) {
  if (preference === "cpu") return true;
  if (!devices) return false;
  const gpus = devices.filter((device) => device.kind === "gpu");
  if (gpus.length === 0) return true;
  return preference === "auto" && gpus.every((device) => device.failed);
}
