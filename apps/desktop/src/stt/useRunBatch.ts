import { t } from "@lingui/core/macro";
import { arch, platform } from "@tauri-apps/plugin-os";
import { useCallback } from "react";

import {
  commands as transcriptionCommands,
  type BatchRefinementSource,
  type BatchProvider,
  type BatchWord,
  type BatchTranscriptPromotion,
  type StoredSpeakerHint,
  type StoredTranscriptWord,
  type TranscriptionParams,
} from "@anlg/plugin-transcription";
import type { AIProviderStorage } from "@anlg/store";
import { toast } from "@anlg/ui/components/ui/toast";

import { BatchResponseProcessingError } from "./batch-response-processing-error";
import { completeCaptureTranscript } from "./capture-completion";
import { useListener } from "./contexts";
import { persistTranscriptWrite } from "./persist-retry";
import { useSTTConnection } from "./useSTTConnection";

import {
  deleteProcessedAudioForRetention,
  normalizeAudioRetention,
} from "~/services/audio-retention";
import { maybeExtractVoiceprintCandidates } from "~/services/voiceprint";
import { useSession, useSessionParticipants } from "~/session/queries";
import { useAiProvidersState } from "~/settings/providers";
import { useConfigValue } from "~/shared/config";
import { id } from "~/shared/utils";
import type { BatchPhase } from "~/store/zustand/listener/batch";
import {
  acknowledgeCompletedBatch,
  notifyBatchCompleted,
} from "~/store/zustand/listener/general-batch";
import type { BatchPersistCallback } from "~/store/zustand/listener/transcript";
import { serializeBatchResumeContext } from "~/stt/batch-resume-context";
import {
  getTranscriptionLanguages,
  isLocalFileSttModel,
  LOCAL_DIARIZATION_TARGET,
  isLocalSttProvider,
  isLocalSttProviderAvailable,
  isOnDeviceSttModel,
  isSupportedLanguagesBatch,
  spokenLanguageHints,
} from "~/stt/capabilities";
import type { SttFeature } from "~/stt/features";
import { dictionaryKeywordBoost, heardDictionaryTerms } from "~/stt/keywords";
import { useMeetingSpelling } from "~/stt/meeting-spelling";
import type { TranscriptRecord } from "~/stt/queries";
import { prepareTranscriptionTarget } from "~/stt/transcription-targets";
import type { SpeakerHintWithId, WordWithId } from "~/stt/types";
import { cloudSttConnection } from "~/stt/useSTTConnection";

type RunOptions = {
  signal?: AbortSignal;
  recovery?: {
    persist: (words: WordWithId[], hints: SpeakerHintWithId[]) => Promise<void>;
  };
  deferAudioFinalization?: boolean;
  handlePersist?: BatchPersistCallback;
  notifyOnCompletion?: boolean;
  phase?: BatchPhase;
  resume?: { provider: BatchProvider; model: string };
  provider?: string;
  model?: string;
  baseUrl?: string;
  apiKey?: string;
  keywords?: string[];
  languages?: string[];
  numSpeakers?: number;
  minSpeakers?: number;
  maxSpeakers?: number;
  promotion?:
    | { scope: "preserve_existing" }
    | { scope: "whole_session" }
    | {
        scope: "current_capture";
        audioOffsetMs: number;
        replaceTranscriptId?: string;
        startedAt: number;
      };
  captureInterval?: { startedAtMs: number; stoppedAtMs: number };
  // Words of the current capture to label with the on-device diarizer instead
  // of transcribing the recording again.
  diarizeWords?: WordWithId[];
  // The live pass told voices apart in `diarizeWords`, so hearing only one in
  // the whole recording is news too.
  voicesHeardLive?: boolean;
  // Keeps the note's transcript as a version before a whole-session
  // transcription replaces it.
  keepVersion?: boolean;
};

type BatchTarget = {
  provider: TranscriptionParams["provider"];
  model: string;
  baseUrl: string;
  apiKey: string;
  label: string;
};

function toStoredTranscriptWord(word: WordWithId): StoredTranscriptWord {
  return {
    ...word,
    metadata: word.metadata as StoredTranscriptWord["metadata"],
  };
}

function toStoredSpeakerHint(hint: SpeakerHintWithId): StoredSpeakerHint {
  return {
    id: hint.id,
    word_id: hint.word_id ?? undefined,
    type: hint.type ?? "",
    value: hint.value as StoredSpeakerHint["value"],
  };
}

function toSpeakerHintWithId(hint: StoredSpeakerHint): SpeakerHintWithId {
  return {
    id: hint.id,
    word_id: hint.word_id ?? "",
    type: hint.type,
    value: hint.value as SpeakerHintWithId["value"],
  };
}

function toBatchRefinementSource(
  transcript: TranscriptRecord,
): BatchRefinementSource {
  return {
    id: transcript.id,
    started_at: transcript.startedAt,
    words: transcript.words.map(toStoredTranscriptWord),
    speaker_hints: transcript.speakerHints.map(toStoredSpeakerHint),
  };
}

export async function reconcileRefinedSpeakerClusters(
  source: TranscriptRecord,
  words: WordWithId[],
  hints: SpeakerHintWithId[],
): Promise<SpeakerHintWithId[]> {
  const result = await transcriptionCommands.reconcileRefinedSpeakerClusters({
    source: toBatchRefinementSource(source),
    words: words.map(toStoredTranscriptWord),
    hints: hints.map(toStoredSpeakerHint),
  });
  if (result.status === "error") throw new Error(result.error);
  return result.data.map(toSpeakerHintWithId);
}

const LOCAL_DIARIZATION_BATCH_TARGET = {
  ...LOCAL_DIARIZATION_TARGET,
  label: LOCAL_DIARIZATION_TARGET.model,
} satisfies BatchTarget;

// The diarizer reads the whole recording, so words move from the capture's
// clock to the file's, the same offset the saved replacement removes again.
function toDiarizeWords(
  words: WordWithId[],
  promotion: RunOptions["promotion"],
): BatchWord[] {
  const offsetMs =
    promotion?.scope === "current_capture" ? promotion.audioOffsetMs : 0;
  let previousEndMs = 0;
  return words.map((word) => {
    const startMs = word.start_ms ?? previousEndMs;
    // An untimed word still needs a length: a zero-length word at the
    // capture's start would be cut by the save that removes the offset.
    const endMs = Math.max(word.end_ms ?? startMs, startMs + 1);
    previousEndMs = endMs;
    return {
      word: word.text ?? "",
      punctuated_word: null,
      start: (startMs + offsetMs) / 1000,
      end: (endMs + offsetMs) / 1000,
      confidence: 1,
      channel: word.channel ?? 0,
      speaker: null,
    };
  });
}

function diarizedWordKey(
  text: string | undefined,
  startMs: number,
  endMs: number,
) {
  return `${Math.round(startMs)}|${Math.round(endMs)}|${(text ?? "").trim()}`;
}

function parseWordMetadata(metadata: unknown): Record<string, unknown> {
  if (typeof metadata === "string") {
    try {
      const parsed: unknown = JSON.parse(metadata);
      return parsed && typeof parsed === "object" && !Array.isArray(parsed)
        ? (parsed as Record<string, unknown>)
        : {};
    } catch {
      return {};
    }
  }
  return metadata && typeof metadata === "object" && !Array.isArray(metadata)
    ? (metadata as Record<string, unknown>)
    : {};
}

// Whether the diarizer told at least two voices apart on some channel; one
// voice per channel changes nothing the transcript shows.
export function separatedSpeakers(hints: SpeakerHintWithId[]) {
  const speakersByChannel = new Map<number, Set<number>>();
  for (const hint of hints) {
    const value = parseWordMetadata(hint.value);
    if (
      typeof value.channel !== "number" ||
      typeof value.speaker_index !== "number"
    ) {
      continue;
    }
    const speakers = speakersByChannel.get(value.channel) ?? new Set();
    speakers.add(value.speaker_index);
    speakersByChannel.set(value.channel, speakers);
  }
  return [...speakersByChannel.values()].some((speakers) => speakers.size > 1);
}

// The diarizer only adds speakers and may move a word to the shared mic, so
// the live word keeps its id, text and metadata (timing provenance included).
function keepLiveWordIdentity(
  liveWords: WordWithId[],
  diarizeWords: BatchWord[],
  words: WordWithId[],
  hints: SpeakerHintWithId[],
) {
  const live = new Map<string, WordWithId[]>();
  liveWords.forEach((word, index) => {
    const sent = diarizeWords[index]!;
    const key = diarizedWordKey(word.text, sent.start * 1000, sent.end * 1000);
    live.set(key, [...(live.get(key) ?? []), word]);
  });
  const ids = new Map<string, string>();
  const keptWords = words.map((word) => {
    const source = live
      .get(diarizedWordKey(word.text, word.start_ms ?? 0, word.end_ms ?? 0))
      ?.shift();
    if (!source) return word;
    ids.set(word.id, source.id);
    const metadata = parseWordMetadata(word.metadata);
    return {
      ...word,
      id: source.id,
      text: source.text,
      metadata: JSON.stringify({
        ...metadata,
        ...parseWordMetadata(source.metadata),
        ...(metadata.shared_mic === true ? { shared_mic: true } : {}),
      }),
    };
  });
  const keptHints = hints.map((hint) => ({
    ...hint,
    word_id: ids.get(hint.word_id ?? "") ?? hint.word_id,
  }));
  return { words: keptWords, hints: keptHints };
}

const DIRECT_BATCH_PROVIDERS: Set<TranscriptionParams["provider"]> = new Set([
  "deepgram",
  "cartesia",
  "soniox",
  "assemblyai",
  "openai",
  "openai_compatible",
  "openrouter",
  "siliconflow",
  "zai",
  "gladia",
  "elevenlabs",
  "mistral",
  "meta",
  "pyannote",
  "aquavoice",
  "cohere",
  "aws_transcribe",
  "azure_speech",
  "google_cloud",
  "google_generative_ai",
  "groq",
  "revai",
  "speechmatics",
  "together",
  "xai",
  "smallestai",
  "wisprflow",
  "scaleway",
  "tinfoil",
  "fishaudio",
  "sarvam",
  "zoom_scribe",
  "corti",
  "speechify",
]);

const STOPPED_TRANSCRIPTION_ERROR_MESSAGE = "Transcription stopped.";
export const EMPTY_CURRENT_CAPTURE_TRANSCRIPT_ERROR_MESSAGE =
  "Batch transcription did not include the current recording.";
const INCOMPLETE_BATCH_TRANSCRIPT_ERROR_MESSAGE =
  "The new transcription returned much less text. Your saved transcript and recording were kept. Try transcribing again.";
const LOCAL_SONIQO_BATCH_TARGET = {
  provider: "soniqo",
  model: "soniqo-parakeet-batch",
  baseUrl: "soniqo://local",
  apiKey: "",
  label: "Soniqo batch transcription",
} satisfies BatchTarget;

export function getBatchProvider(
  provider: string,
  model: string,
): TranscriptionParams["provider"] | null {
  if (provider === "amazon_bedrock") return "openai";

  if (provider === "litellm") return "openai_compatible";

  if (provider === "custom" || provider === "cloudflare_workers_ai") {
    return "deepgram";
  }

  if (
    isLocalFileSttModel(provider, model) ||
    (provider === "gguf" && isOnDeviceSttModel(provider, model))
  ) {
    return "whispercpp";
  }

  if (provider === "soniqo") return "soniqo";
  if (provider === "apple_speech" || provider === "apple-speech") {
    return "applespeech";
  }
  if (DIRECT_BATCH_PROVIDERS.has(provider as TranscriptionParams["provider"])) {
    return provider as TranscriptionParams["provider"];
  }
  return null;
}

export function canRunBatchTranscription(
  _conn: { provider: string; model: string } | null,
  _modelOverride?: string,
) {
  return true;
}

export function getBatchFallbackTarget({
  currentPlatform = platform(),
  currentArch = arch(),
}: {
  currentPlatform?: ReturnType<typeof platform>;
  currentArch?: ReturnType<typeof arch>;
} = {}): BatchTarget | null {
  return isLocalSttProviderAvailable(
    LOCAL_SONIQO_BATCH_TARGET.provider,
    currentPlatform,
    currentArch,
  )
    ? LOCAL_SONIQO_BATCH_TARGET
    : null;
}

async function canUseBatchTarget(
  provider: TranscriptionParams["provider"],
  model: string,
  languages: readonly string[],
) {
  return isSupportedLanguagesBatch(provider, model, languages);
}

function selectedProviderLabel(
  conn: { provider: string; model: string } | null,
  modelOverride?: string,
) {
  if (!conn) {
    return t`the selected speech-to-text provider`;
  }

  return modelOverride ?? conn.model ?? conn.provider;
}

function sameBatchTarget(
  a: Pick<BatchTarget, "provider" | "model"> | null,
  b: Pick<BatchTarget, "provider" | "model">,
) {
  return a?.provider === b.provider && a.model === b.model;
}

export function isStoppedTranscriptionError(error: unknown) {
  return (
    (error instanceof Error ? error.message : String(error)) ===
    STOPPED_TRANSCRIPTION_ERROR_MESSAGE
  );
}

function isTranscriptionAuthenticationError(error: unknown) {
  const message = error instanceof Error ? error.message : String(error);
  return /authentication failed|invalid_token|unauthorized|\b401\b/i.test(
    message,
  );
}

export function isTerminalTranscriptionError(error: unknown) {
  const message = error instanceof Error ? error.message : String(error);
  return (
    error instanceof BatchResponseProcessingError ||
    message === EMPTY_CURRENT_CAPTURE_TRANSCRIPT_ERROR_MESSAGE ||
    message === INCOMPLETE_BATCH_TRANSCRIPT_ERROR_MESSAGE ||
    isTranscriptionAuthenticationError(error) ||
    /corrupt or unsupported|unsupported (?:audio|data)|invalid audio|no speech|empty transcript/i.test(
      message,
    ) ||
    /\b(?:400|403|404|413|415|422)\b|bad request|invalid api key/i.test(message)
  );
}

/**
 * The fallback model as a batch target, its local server started when it
 * needs one; `null` when it is not set up or is `failed` itself.
 */
async function resolveFallbackTarget(
  fallback: { provider: string; model: string } | null,
  failed: Pick<BatchTarget, "provider" | "model">,
  providers: Record<string, AIProviderStorage>,
): Promise<{ target: BatchTarget; restore: () => Promise<void> } | null> {
  if (!fallback) return null;
  const provider = getBatchProvider(fallback.provider, fallback.model);
  if (!provider || sameBatchTarget(failed, { provider, model: fallback.model }))
    return null;
  const connection = isLocalSttProvider(fallback.provider)
    ? { baseUrl: "", apiKey: "" }
    : cloudSttConnection(
        fallback.provider,
        fallback.model,
        providers[`stt:${fallback.provider}`],
      );
  if (!connection) return null;
  const prepared = await prepareTranscriptionTarget({
    ...fallback,
    baseUrl: connection.baseUrl,
  });
  return {
    target: {
      provider,
      model: fallback.model,
      baseUrl: prepared.baseUrl,
      apiKey: connection.apiKey,
      label: fallback.model,
    },
    restore: prepared.restore,
  };
}

export function getSessionSpeakerCount(
  participantHumanIds: Iterable<string>,
  selfHumanId?: string | null,
): number | undefined {
  const humanIds = new Set(
    Array.from(participantHumanIds).filter((humanId) => Boolean(humanId)),
  );

  if (typeof selfHumanId === "string" && selfHumanId) {
    humanIds.add(selfHumanId);
  }

  return humanIds.size > 1 ? humanIds.size : undefined;
}

export const useRunBatch = (
  sessionId: string,
  feature: SttFeature = "notes",
) => {
  const session = useSession(sessionId);
  const participants = useSessionParticipants(sessionId);

  const startTranscription = useListener((state) => state.startTranscription);
  const stopTranscription = useListener((state) => state.stopTranscription);
  const { conn } = useSTTConnection(feature);
  const aiLanguage = useConfigValue("ai_language");
  const spokenLanguages = useConfigValue("spoken_languages");
  const languageAuto = useConfigValue("spoken_language_auto") === true;
  const dictionaryStrength = useConfigValue(
    "personalization_dictionary_strength",
  );
  const storedDictionaryTerms = useConfigValue(
    "personalization_dictionary_terms",
  );
  const dictionaryTerms = heardDictionaryTerms(
    storedDictionaryTerms,
    dictionaryStrength,
  );
  const meetingSpelling = useMeetingSpelling();
  const fallbackProvider = useConfigValue("stt_fallback_provider");
  const fallbackModel = useConfigValue("stt_fallback_model");
  const { providers: sttProviders } = useAiProvidersState("stt");
  const configuredRetention = normalizeAudioRetention(
    useConfigValue("audio_retention"),
  );
  // A sensitive meeting keeps no audio once it is transcribed.
  const audioRetention = session?.sensitive ? "none" : configuredRetention;
  const rememberSpeakers = useConfigValue("remember_speakers") === true;
  const noiseCleanup = useConfigValue("meeting_noise_cleanup");
  const ownVoiceOnly = useConfigValue("meeting_own_voice_only");

  return useCallback(
    async (filePath: string, options?: RunOptions) => {
      options?.signal?.throwIfAborted();
      if (!startTranscription) {
        throw new Error(
          t`STT connection is not available. Please configure your speech-to-text provider.`,
        );
      }

      const languages =
        options?.languages ??
        getTranscriptionLanguages(aiLanguage, spokenLanguages);
      const currentPlatform = platform();
      const currentArch = arch();
      const selectedProviderId = options?.provider ?? conn?.provider;
      const selectedModel = options?.model ?? conn?.model;
      const selectedProvider =
        selectedProviderId && selectedModel
          ? getBatchProvider(selectedProviderId, selectedModel)
          : null;
      // An explicit endpoint selects a target even when no provider is set up.
      const selectedBaseUrl = options?.baseUrl ?? conn?.baseUrl;
      const selectedTarget =
        selectedBaseUrl !== undefined && selectedModel && selectedProvider
          ? {
              provider: selectedProvider,
              model: selectedModel,
              baseUrl: selectedBaseUrl,
              apiKey: options?.apiKey ?? conn?.apiKey ?? "",
              label: selectedModel,
            }
          : null;
      const selectedOnDeviceUnsupported = !!(
        selectedTarget &&
        (isOnDeviceSttModel(selectedProviderId, selectedModel) ||
          isLocalFileSttModel(selectedProviderId, selectedModel)) &&
        !isLocalSttProviderAvailable(
          selectedProviderId,
          currentPlatform,
          currentArch,
        )
      );
      const selectedTargetSupported =
        selectedTarget && !selectedOnDeviceUnsupported
          ? await canUseBatchTarget(
              selectedTarget.provider,
              selectedTarget.model,
              languages,
            )
          : false;
      options?.signal?.throwIfAborted();
      const fallbackTarget = getBatchFallbackTarget({
        currentPlatform,
        currentArch,
      });
      const shouldUseSelectedTarget =
        selectedTargetSupported ||
        (fallbackTarget && sameBatchTarget(selectedTarget, fallbackTarget));
      const resolvedTarget = options?.diarizeWords
        ? LOCAL_DIARIZATION_BATCH_TARGET
        : options?.resume
          ? {
              provider: options.resume.provider,
              model: options.resume.model,
              baseUrl: conn?.baseUrl ?? "",
              apiKey: conn?.apiKey ?? "",
              label: options.resume.model,
            }
          : shouldUseSelectedTarget
            ? (selectedTarget ?? fallbackTarget)
            : fallbackTarget;

      if (!resolvedTarget) {
        const providerLabel = selectedProviderLabel(conn, selectedModel);
        throw new Error(
          selectedTarget && !selectedOnDeviceUnsupported
            ? t`${providerLabel} is not available for batch transcription with the selected languages. Choose languages it supports, or configure another speech-to-text provider.`
            : t`${providerLabel} is not available for batch transcription on this platform. Configure a batch-capable speech-to-text provider.`,
        );
      }
      // The fallback model takes over when this one fails.
      let target: BatchTarget = resolvedTarget;

      if (
        !shouldUseSelectedTarget &&
        !options?.recovery &&
        !options?.resume &&
        !options?.diarizeWords
      ) {
        const unavailableLabel = selectedTarget
          ? selectedProviderLabel(conn, selectedModel)
          : selectedProviderLabel(conn);
        const fallbackLabel = target.label;
        toast.warning(t`Using a batch transcription provider`, {
          description: t`${unavailableLabel} is not available for batch transcription. Using ${fallbackLabel} instead.`,
        });
      }

      const createdAt = new Date().toISOString();
      const startedAt = options?.captureInterval?.startedAtMs ?? Date.now();
      const memoMd = session?.raw_md ?? "";
      let keywords = options?.keywords;
      if (keywords === undefined) {
        const { getSessionKeywords } = await import("./useKeywords");
        keywords = await getSessionKeywords({
          sessionId,
          dictionaryTerms,
        });
      }
      options?.signal?.throwIfAborted();
      let transcriptId: string | null = null;
      const inferredNumSpeakers =
        options?.numSpeakers === undefined &&
        options?.minSpeakers === undefined &&
        options?.maxSpeakers === undefined
          ? getSessionSpeakerCount(
              participants
                .filter((participant) => participant.source !== "excluded")
                .map((participant) => participant.humanId),
              session?.user_id,
            )
          : undefined;

      const handlePersist: BatchPersistCallback | undefined =
        options?.handlePersist;
      let stagedWords: WordWithId[] = [];
      let stagedHints: SpeakerHintWithId[] = [];

      const persist =
        handlePersist ??
        ((words, hints, persistOptions) => {
          if (words.length === 0) {
            return;
          }

          const newWords: WordWithId[] = [];
          const newWordIds: string[] = [];

          words.forEach((word) => {
            const wordId = id();

            newWords.push({
              id: wordId,
              text: word.text,
              start_ms: word.start_ms,
              end_ms: word.end_ms,
              channel: word.channel,
              metadata: word.metadata
                ? JSON.stringify(word.metadata)
                : undefined,
            });

            newWordIds.push(wordId);
          });

          const newHints: SpeakerHintWithId[] = [];

          hints.forEach((hint) => {
            if (hint.data.type !== "provider_speaker_index") {
              return;
            }

            const wordId = newWordIds[hint.wordIndex];
            const word = words[hint.wordIndex];

            if (!wordId || !word) {
              return;
            }

            newHints.push({
              id: id(),
              word_id: wordId,
              type: "provider_speaker_index",
              value: JSON.stringify({
                provider: hint.data.provider ?? target.provider,
                channel: hint.data.channel ?? word.channel,
                speaker_index: hint.data.speaker_index,
              }),
            });
          });

          transcriptId ??= id();
          if (persistOptions?.mode === "replace") {
            stagedWords = [];
            stagedHints = [];
          }
          stagedWords.push(...newWords);
          stagedHints.push(...newHints);
        });

      const jobId = options?.recovery ? `${sessionId}:recovery` : sessionId;
      const diarizeWords = options?.diarizeWords
        ? toDiarizeWords(options.diarizeWords, options.promotion)
        : [];
      const hintsFor = (target: BatchTarget) =>
        options?.languages ??
        spokenLanguageHints(languages, {
          auto: languageAuto,
          provider: target.provider,
          model: target.model,
        });
      let hintedLanguages = hintsFor(target);
      const params: TranscriptionParams = {
        session_id: jobId,
        provider: target.provider,
        file_path: filePath,
        model: target.model,
        base_url: target.baseUrl,
        api_key: target.apiKey,
        keywords,
        keyword_boost: dictionaryKeywordBoost(dictionaryStrength),
        languages: hintedLanguages,
        num_speakers: options?.numSpeakers ?? inferredNumSpeakers,
        min_speakers: options?.minSpeakers,
        max_speakers: options?.maxSpeakers,
        diarize_words: diarizeWords,
        noise_cleanup: noiseCleanup,
        own_voice_of: ownVoiceOnly ? session?.user_id || null : null,
        resume_context:
          !handlePersist &&
          !options?.recovery &&
          !options?.deferAudioFinalization &&
          options?.promotion?.scope === "whole_session"
            ? serializeBatchResumeContext({ promotion: "whole_session" })
            : null,
      };

      // A caller's own persist can't take words back, so a run that already
      // handed it some is not tried again with the fallback model.
      let handedToCaller = false;
      const run = async (params: TranscriptionParams) => {
        options?.signal?.throwIfAborted();
        try {
          await startTranscription(params, {
            signal: options?.signal,
            handlePersist: (...args) => {
              if (options?.signal?.aborted) return;
              handedToCaller ||= Boolean(handlePersist);
              return persist(...args);
            },
            notifyOnCompletion: false,
            recovery: Boolean(options?.recovery),
            phase: options?.phase,
          });
          options?.signal?.throwIfAborted();
        } finally {
          if (options?.signal?.aborted) {
            await stopTranscription(jobId).catch(() => {});
          }
        }
      };
      const noSpeech = (error: unknown) =>
        error instanceof Error &&
        error.message === "No speech was detected in the audio.";
      try {
        await run(params);
      } catch (error) {
        options?.signal?.throwIfAborted();
        const fallback =
          !options?.diarizeWords &&
          !options?.resume &&
          !handedToCaller &&
          !isStoppedTranscriptionError(error) &&
          !noSpeech(error)
            ? await resolveFallbackTarget(
                fallbackProvider && fallbackModel
                  ? { provider: fallbackProvider, model: fallbackModel }
                  : null,
                target,
                sttProviders as Record<string, AIProviderStorage>,
              ).catch((fallbackError: unknown) => {
                console.error(
                  "[stt] fallback model unavailable",
                  fallbackError,
                );
                return null;
              })
            : null;
        if (fallback) {
          const failedLabel = target.label;
          const fallbackLabel = fallback.target.label;
          toast.warning(t`Trying your fallback model`, {
            id: `stt-fallback-${jobId}`,
            description: t`${failedLabel} could not transcribe this recording. Trying ${fallbackLabel} instead.`,
          });
          target = fallback.target;
          hintedLanguages = hintsFor(target);
          stagedWords = [];
          stagedHints = [];
          try {
            await run({
              ...params,
              provider: target.provider,
              model: target.model,
              base_url: target.baseUrl,
              api_key: target.apiKey,
              languages: hintedLanguages,
            });
          } catch (fallbackError) {
            options?.signal?.throwIfAborted();
            if (!(options?.recovery && noSpeech(fallbackError))) {
              throw fallbackError;
            }
          } finally {
            await fallback.restore().catch(console.error);
          }
        } else if (!(options?.recovery && noSpeech(error))) {
          throw error;
        }
      }

      // Resolved for callers that record what transcribed the audio: the
      // fallback when the selected model could not.
      // `separated` answers a diarize-only run: false when the transcript
      // was left as it was because no second voice turned up.
      const used: {
        provider: TranscriptionParams["provider"];
        model: string;
        languages: string[];
        separated?: boolean;
      } = {
        provider: target.provider,
        model: target.model,
        languages: hintedLanguages,
      };
      if (options?.recovery) {
        options.signal?.throwIfAborted();
        await options.recovery.persist(stagedWords, stagedHints);
        await acknowledgeCompletedBatch(jobId);
        return used;
      }
      if (options?.diarizeWords) {
        if (!options.voicesHeardLive && !separatedSpeakers(stagedHints)) {
          // Nothing to show for the pass: the live transcript stays as it is.
          await acknowledgeCompletedBatch(jobId);
          return { ...used, separated: false };
        }
        ({ words: stagedWords, hints: stagedHints } = keepLiveWordIdentity(
          options.diarizeWords,
          diarizeWords,
          stagedWords,
          stagedHints,
        ));
      }

      try {
        if (!handlePersist) {
          const promotion = options?.promotion ?? {
            scope: "preserve_existing",
          };
          const refinementPromotion: BatchTranscriptPromotion =
            promotion.scope === "current_capture"
              ? {
                  scope: "current_capture",
                  audio_offset_ms: promotion.audioOffsetMs,
                  replace_transcript_id: promotion.replaceTranscriptId,
                  started_at: promotion.startedAt,
                }
              : { scope: promotion.scope };
          const saved = await persistTranscriptWrite(async () => {
            const result = await transcriptionCommands.saveBatchTranscript({
              session_id: sessionId,
              transcript_id: transcriptId,
              owner_user_id: session?.user_id ?? "",
              created_at: createdAt,
              started_at: startedAt,
              memo: memoMd,
              provider: target.provider,
              model: target.model,
              words: stagedWords.map(toStoredTranscriptWord),
              hints: stagedHints.map(toStoredSpeakerHint),
              promotion: refinementPromotion,
              mark_audio_complete: !options?.deferAudioFinalization,
              vocabulary: meetingSpelling?.vocabulary ?? [],
              fuzzy: meetingSpelling?.fuzzy ?? "off",
              keep_version: options?.keepVersion === true,
            });
            if (result.status === "error") {
              throw new Error(result.error);
            }
            return result.data;
          });
          if (saved.status === "empty_current_capture") {
            throw new Error(EMPTY_CURRENT_CAPTURE_TRANSCRIPT_ERROR_MESSAGE);
          }
          if (saved.status === "truncated") {
            throw new Error(INCOMPLETE_BATCH_TRANSCRIPT_ERROR_MESSAGE);
          }
          if (saved.status === "saved" && saved.transcript_id) {
            if (options?.captureInterval) {
              await persistTranscriptWrite(() =>
                completeCaptureTranscript(
                  sessionId,
                  saved.transcript_id!,
                  options.captureInterval!.stoppedAtMs,
                ),
              );
            }
            await maybeExtractVoiceprintCandidates({
              enabled: rememberSpeakers,
              sessionId,
              transcriptId: saved.transcript_id,
              audioPath: filePath,
            });
          }
        }
        if (!options?.deferAudioFinalization) {
          await deleteProcessedAudioForRetention(audioRetention, sessionId);
        }
      } catch (error) {
        if (
          error instanceof BatchResponseProcessingError ||
          (error instanceof Error &&
            (error.message === EMPTY_CURRENT_CAPTURE_TRANSCRIPT_ERROR_MESSAGE ||
              error.message === INCOMPLETE_BATCH_TRANSCRIPT_ERROR_MESSAGE))
        ) {
          throw error;
        }
        throw new BatchResponseProcessingError(error);
      }
      await acknowledgeCompletedBatch(jobId);
      if (options?.notifyOnCompletion !== false) {
        await notifyBatchCompleted();
      }
      return options?.diarizeWords ? { ...used, separated: true } : used;
    },
    [
      conn,
      aiLanguage,
      languageAuto,
      audioRetention,
      dictionaryTerms,
      dictionaryStrength,
      noiseCleanup,
      ownVoiceOnly,
      meetingSpelling,
      fallbackModel,
      fallbackProvider,
      rememberSpeakers,
      sttProviders,
      session,
      participants,
      spokenLanguages,
      startTranscription,
      stopTranscription,
      sessionId,
    ],
  );
};
