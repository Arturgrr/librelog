import { t } from "@lingui/core/macro";
import { Channel } from "@tauri-apps/api/core";
import { platform } from "@tauri-apps/plugin-os";
import { useRef, useState } from "react";

import {
  commands as dictation,
  type ContextExclusions,
  type DictationAttached,
  type DictationKind,
  type HudEvent,
  type LiveTypingEnd,
  type RecordingUpdate,
  type ReturnTarget,
  type SendPhrase,
  type StopPhrase,
} from "@anlg/plugin-dictation";
import { commands as permissions } from "@anlg/plugin-permissions";
import { type DictationCue, commands as sfx } from "@anlg/plugin-sfx";
import {
  commands as shortcuts,
  events,
  type DictationShortcut,
  type ShortcutMode,
} from "@anlg/plugin-shortcut";
import { commands as transcription } from "@anlg/plugin-transcription";
import { toast } from "@anlg/ui/components/ui/toast";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { askInAnswerPanel, assistantQuestion } from "./answer-panel";
import { showDictationChanges } from "./changes";
import { ClamshellMicrophone } from "./clamshell-microphone";
import { chooseCleanupPrompt, useCleanupPrompts } from "./cleanup-prompts";
import { copyDictation, keepOnClipboard } from "./clipboard";
import { codeCommandsOn } from "./code-commands";
import { DictationController, type DictationFailure } from "./controller";
import {
  type CopiedDuring,
  watchCopiedDuring,
  withCopiedText,
} from "./copied-during";
import {
  dictationAudioBehaviors,
  recordingEnvironmentConfig,
} from "./environment";
import { recordDictation } from "./history/store";
import { wantsHoldHint } from "./hold-hint";
import {
  hudPositionBesideAnnotate,
  normalizeHudBottomGap,
  useHudAppearance,
  normalizeHudPosition,
} from "./hud-position";
import { InputChannels } from "./input-channels";
import { InsertionOptions } from "./insertion-options";
import { useLanguageSuggestion } from "./language-suggestion";
import {
  rankDictationKeywords,
  readDictationField,
  recordUsedTerms,
  watchCorrection,
} from "./learning";
import { saveVoiceMemo } from "./memo";
import {
  MAX_SCREEN_TERMS,
  modeRules,
  useDictationModes,
  spokenMode,
  withMode,
} from "./modes";
import { contextExcluded, extraContext, readMoreContext } from "./more-context";
import {
  AUDIO_MODEL_DEADLINE_MS,
  audioDictationSystemPrompt,
  transcribeWithAudioModel,
  useAudioDictationModel,
} from "./multimodal";
import { DictationMute } from "./mute";
import {
  finishDictationOutput,
  useOutputRules,
  useSendPhrase,
  useStopPhrase,
} from "./output";
import { switchModelForDictation } from "./preset-switch";
import { useActiveDictationPreset } from "./presets";
import {
  fuzzySensitivity,
  NothingToRewrite,
  refineTranscript,
  useCleanupPreferences,
  useSpokenLanguageDetected,
  useSpokenRules,
  VoiceEditFailed,
  type RefineOptions,
} from "./refine";
import {
  isMicrophoneOpenFailure,
  restartMacAudioAction,
} from "./restart-audio";
import { runDictationScripts, useDictationScripts } from "./scripts";
import { sendAfterInsert } from "./send";
import { isHandsFree, useDictationShortcutEntries } from "./shortcut-modes";
import { SoundSettings } from "./sound-settings";
import { donePlays, normalizeSoundSet, soundLevel } from "./sounds";
import {
  type DictationCommand,
  type DictationPrint,
  type PrintResult,
  shortcutsReleased,
  useDictationStatus,
} from "./state";
import { takeTaughtDictation } from "./teach";
import { appendDictationToFile } from "./to-file";
import { TranslationFailed, translateDictation } from "./translate";
import { rememberInsertion } from "./undo";
import { readVoiceCommand, runVoiceCommand } from "./voice-commands";
import {
  hasVoiceEditDraft,
  openVoiceEditPreview,
  reviseDraft,
  reviseVoiceEditDraft,
} from "./voice-edit-preview";
import { useWakeWordState, WakeWord } from "./wake-word";

import {
  useDictationCleanupModel,
  useDictationCleanupPrewarm,
  useLanguageModel,
} from "~/ai/hooks/useLLMConnection";
import { useAnnotateStatus } from "~/annotate/state";
import { localizeExternalMessage } from "~/i18n/external-messages";
import { setSettingValue, useSettingsReady } from "~/settings/queries";
import { isAppStoreBuild } from "~/shared/app-store";
import { useConfigValue, useDictionaryEntries } from "~/shared/config";
import { useLocalUserId } from "~/shared/owner-user";
import { runUserHook } from "~/shared/user-hooks";
import { useShortcutKeys } from "~/shortcuts/bindings";
import { useListener } from "~/stt/contexts";
import { dictionaryKeywordBoost, heardDictionaryTerms } from "~/stt/keywords";
import { holdLocalModelUntilReleased } from "~/stt/local-model-hold";
import { useMicrophoneDevice } from "~/stt/microphone-priority";
import { getBatchProvider, useRunBatch } from "~/stt/useRunBatch";
import { useSTTConnection } from "~/stt/useSTTConnection";
export { useDictationStatus } from "./state";

let lifecycle: Promise<void> = Promise.resolve();

// How long the start cue sounds once it plays. Muting or lowering other audio
// waits for it, so the cue is heard, unless the last dictation left other
// audio quiet: it then stays quiet throughout.
const START_CUE_MS = 350;

// How long a dictation waits for the speech model its mode switched to: a
// large on-device model can take this long to load the first time.
const MODEL_SWITCH_MS = 90_000;

// How long Return waits after a dictation that ended with the send phrase,
// so Escape can still keep it from going.
const SPOKEN_SEND_DELAY_MS = 2_000;

// A cancelled dictation shorter than this is not worth keeping.
const MIN_KEPT_CANCELLED_MS = 1_000;

/** What a press asks for beside what the core keeps of it. */
type DictationRequest = {
  /** The mode of the shortcut pressed; Tap for the CLI. */
  mode: ShortcutMode;
  /** The microphone this one dictation records from, from the CLI. */
  microphone: string | null;
  print?: DictationPrint;
  /** Return, pressed with the shortcut that ended it, asked to send it. */
  send?: boolean;
  /** How long its shortcut was down, unless a double tap locked it. */
  heldMs?: number;
};

const EXTRA_KINDS = ["raw", "cleanup", "memo"] as const;

type CopiedText = { watch: CopiedDuring; items: string[] };

/** What was copied while it recorded, unless its app is kept out of context. */
async function copiedFor(context: {
  copied: CopiedText | null;
  exclusions: ContextExclusions | null;
}): Promise<string[]> {
  const items = context.copied?.items ?? [];
  if (items.length === 0) return items;
  if (context.exclusions && (await contextExcluded(context.exclusions)))
    return [];
  return items;
}

export function waitForDictationCleanup() {
  return lifecycle;
}

export function DictationLifecycle() {
  const settingsReady = useSettingsReady();
  const enabled = useConfigValue("dictation_enabled");

  if (!settingsReady || !enabled) return null;
  return (
    <TranscriptRetention>
      <InsertionOptions />
      <MicrophoneOptions />
      <InputChannels />
      <WarmMicrophone />
      <WakeWord />
      <DictationMute />
      <SoundSettings />
      <ClamshellMicrophone />
      <ActiveDictation />
    </TranscriptRetention>
  );
}

// Opens and closes the open microphone one change at a time, in order.
let warmMicrophone: Promise<unknown> = Promise.resolve();

// How often the open microphone checks again for microphone access.
const ACCESS_RETRY_MS = 3_000;

/** Resolves false while macOS has not allowed microphone access. */
function setWarmMicrophone(
  enabled: boolean,
  device: string | null,
  avoidBluetooth: boolean,
) {
  const change = warmMicrophone.then(async () => {
    // Without microphone access, opening it would prompt out of the blue.
    if (
      enabled &&
      platform() === "macos" &&
      unwrap(await permissions.checkPermission("microphone")) !== "authorized"
    )
      return false;
    unwrap(await dictation.setWarmMicrophone(enabled, device, avoidBluetooth));
    return true;
  });
  const settled = change.catch((error: unknown) => {
    console.warn("[dictation] the microphone could not stay open", error);
    return true;
  });
  warmMicrophone = settled;
  return settled;
}

/**
 * Keeps the microphone open while dictation is on and "Keep microphone
 * ready" is, so each dictation starts a moment before its shortcut, or while
 * the wake word is listened for.
 */
function WarmMicrophone() {
  const ready = useConfigValue("dictation_warm_microphone");
  const listens = useWakeWordState((state) => state.listens);
  const enabled = ready || listens;
  const microphone = useMicrophoneDevice();
  const avoidBluetooth = useConfigValue("dictation_avoid_bluetooth_microphone");
  if (!enabled) return null;
  return (
    <OpenMicrophone
      key={`${microphone}:${avoidBluetooth}`}
      device={microphone || null}
      avoidBluetooth={avoidBluetooth}
    />
  );
}

function OpenMicrophone({
  device,
  avoidBluetooth,
}: {
  device: string | null;
  avoidBluetooth: boolean;
}) {
  useMountEffect(() => {
    let mounted = true;
    let retry: ReturnType<typeof setTimeout> | undefined;
    // Opens once microphone access is allowed, without asking for it.
    const open = () =>
      void setWarmMicrophone(true, device, avoidBluetooth).then((opened) => {
        if (!opened && mounted) retry = setTimeout(open, ACCESS_RETRY_MS);
      });
    open();
    return () => {
      mounted = false;
      clearTimeout(retry);
      void setWarmMicrophone(false, null, avoidBluetooth);
    };
  });
  return null;
}

// Applies the microphone options one change at a time, in order.
let microphoneOptions: Promise<unknown> = Promise.resolve();

function setMicrophoneOptions(
  keepOpenSeconds: number,
  voiceIsolation: boolean,
  noiseReduction: boolean,
  /** Whose voice dictation keeps to; none keeps everyone. */
  ownVoiceOf: string | null,
) {
  microphoneOptions = microphoneOptions
    .then(async () => {
      const ownVoiceOnly =
        ownVoiceOf !== null &&
        unwrap(await transcription.loadOwnVoice(ownVoiceOf));
      unwrap(
        await dictation.setMicrophoneOptions(
          keepOpenSeconds,
          voiceIsolation,
          noiseReduction,
          ownVoiceOnly,
        ),
      );
    })
    .catch((error: unknown) => {
      console.warn("[dictation] the microphone options did not apply", error);
    });
}

/**
 * How long the microphone stays open after a dictation, and whether it
 * records through voice processing (macOS) or noise reduction (Linux and
 * Windows), and keeps only your voice.
 */
function MicrophoneOptions() {
  const keepOpen = useConfigValue("dictation_keep_microphone_open_seconds");
  const voiceIsolation =
    useConfigValue("dictation_voice_isolation") && platform() === "macos";
  const noiseReduction =
    useConfigValue("dictation_noise_reduction") && platform() !== "macos";
  const userId = useLocalUserId();
  const ownVoiceOf = useConfigValue("dictation_own_voice_only") ? userId : null;
  // Dictation turned off: nothing keeps the microphone open. Only then, so
  // a change of options reopens the microphone once, not twice.
  useMountEffect(() => () => setMicrophoneOptions(0, false, false, null));
  return (
    <ApplyMicrophoneOptions
      key={`${keepOpen}:${voiceIsolation}:${noiseReduction}:${ownVoiceOf}`}
      keepOpenSeconds={Math.max(0, Math.round(keepOpen))}
      voiceIsolation={voiceIsolation}
      noiseReduction={noiseReduction}
      ownVoiceOf={ownVoiceOf}
    />
  );
}

function ApplyMicrophoneOptions({
  keepOpenSeconds,
  voiceIsolation,
  noiseReduction,
  ownVoiceOf,
}: {
  keepOpenSeconds: number;
  voiceIsolation: boolean;
  noiseReduction: boolean;
  ownVoiceOf: string | null;
}) {
  useMountEffect(() => {
    setMicrophoneOptions(
      keepOpenSeconds,
      voiceIsolation,
      noiseReduction,
      ownVoiceOf,
    );
  });
  return null;
}

/** What the registered shortcuts drive; it outlives their registration. */
type Dictation = {
  /** `kind` is what the shortcut that started a dictation is for. */
  onShortcut: (event: {
    type: string;
    kind: DictationKind;
    mode: ShortcutMode;
  }) => void;
  /** Cancels the capture in progress; resolves once it let go of the recorder and Escape. */
  stopCapture: () => Promise<void>;
  onError: (error: unknown) => void;
};

function TranscriptRetention({ children }: { children: React.ReactNode }) {
  useMountEffect(() => () => {
    useDictationStatus.setState({ lastTranscript: "", lastHeard: "" });
  });
  return children;
}

// Names this load of the page, so that after a reload the next dictation takes
// live typing over from the one nothing will finish.
const PAGE = crypto.randomUUID();

// Live typing (Labs, Linux; on macOS, editors that hide their text): the live
// preview's words in the focused field as they come, one edit at a time and in
// order. The newest words wait for the edit before them, and replace any that
// wait already. Once a type fails it stops; the finished dictation then goes in
// as usual. `onTyping` hears, after each edit, whether it still types live.
function liveTyper(onTyping?: (typing: boolean) => void) {
  const token = `${PAGE}/${crypto.randomUUID()}`;
  let queue = Promise.resolve(true);
  let finished: Promise<LiveTypingEnd> | null = null;
  let waiting: { text: string; tentative: string } | null = null;
  return {
    type(text: string, tentative: string) {
      if (finished) return;
      const queued = waiting !== null;
      waiting = { text, tentative };
      if (queued) return;
      queue = queue.then((typing) => {
        const words = waiting;
        waiting = null;
        return typing && words && !finished
          ? dictation
              .typeDictationLive(token, words.text, words.tentative)
              .catch(() => false)
              .then((still) => {
                onTyping?.(still);
                return still;
              })
          : typing;
      });
    },
    finish(text: string | null) {
      finished ??= queue.then(() =>
        dictation
          .finishLiveTyping(token, text)
          .catch(() => ({ placed: false, rest: text })),
      );
      return finished;
    },
  };
}

function unwrap<T>(
  result: { status: "ok"; data: T } | { status: "error"; error: string },
): T {
  if (result.status === "error") throw new Error(result.error);
  return result.data;
}

// This computer or its network, where a self-hosted server may live; an
// address that isn't a web URL is one of Librelog's own engines.
function isLocalServer(baseUrl: string) {
  let host: string;
  try {
    const url = new URL(baseUrl);
    if (!/^(?:https?|wss?):$/u.test(url.protocol)) return true;
    host = url.hostname.toLowerCase();
  } catch {
    return true;
  }
  if (host === "localhost" || /\.(?:localhost|local)$/u.test(host)) return true;
  if (host.startsWith("[")) return /^\[(?:::1?\]|f[cd]|fe[89ab])/u.test(host);
  const ipv4 = /^(\d+)\.(\d+)\.\d+\.\d+$/u.exec(host);
  if (!ipv4) return false;
  const [a, b] = [Number(ipv4[1]), Number(ipv4[2])];
  return (
    [0, 10, 127].includes(a) ||
    (a === 169 && b === 254) ||
    (a === 172 && b >= 16 && b <= 31) ||
    (a === 192 && b === 168)
  );
}

// Dictations already accepted outlive a change of shortcuts or their modes, a
// retry and a shortcut being recorded: only turning dictation off, or Cancel,
// drops them.
function ActiveDictation() {
  const entries = useDictationShortcutEntries();
  const extraKeys = {
    raw: useShortcutKeys("dictation_raw_shortcut"),
    cleanup: useShortcutKeys("dictation_cleanup_shortcut"),
    memo: useShortcutKeys("dictation_memo_shortcut"),
  };
  const cancelKeys = useShortcutKeys("dictation_cancel_shortcut");
  const extras = EXTRA_KINDS.flatMap((kind) =>
    extraKeys[kind].map((shortcut) => ({ kind, shortcut })),
  );
  const configured: DictationShortcut[] = [
    ...entries,
    // They trigger as the first shortcut does.
    ...extras.map(({ shortcut }) => ({
      shortcut,
      mode: entries[0]?.mode ?? ("tap" as const),
    })),
  ];
  const kinds: DictationKind[] = [
    ...entries.map(() => "dictation" as const),
    ...extras.map(({ kind }) => kind),
  ];
  const released = useDictationStatus(shortcutsReleased);
  const retry = useDictationStatus((state) => state.retry);
  const [session, setSession] = useState<Dictation | null>(null);
  const id = useRef(`system-dictation-${crypto.randomUUID()}`).current;
  const runBatch = useRunBatch(id, "dictation");
  const stopTranscription = useListener((state) => state.stopTranscription);
  const microphone = useMicrophoneDevice();
  const avoidBluetooth = useConfigValue("dictation_avoid_bluetooth_microphone");
  const livePreview = useConfigValue("dictation_live_preview");
  const liveTypingLinux = useConfigValue("dictation_live_typing");
  const liveTypingCanvas = useConfigValue("dictation_live_typing_canvas");
  const liveTyping =
    platform() === "linux"
      ? liveTypingLinux
      : platform() === "macos" && liveTypingCanvas;
  const fasterLiveText = useConfigValue("dictation_faster_live_text");
  const dictionary = useConfigValue("personalization_dictionary_terms");
  const dictionaryStrength = useConfigValue(
    "personalization_dictionary_strength",
  );
  const replacements = useConfigValue(
    "personalization_dictionary_replacements",
  );
  const vocabulary = useDictionaryEntries();
  const fuzzy = fuzzySensitivity(
    useConfigValue("personalization_dictionary_fuzzy"),
  );
  const codeCommands = useConfigValue("dictation_code_commands");
  const cleanupPrompts = useCleanupPrompts();
  const cleanupPrompt = useConfigValue("dictation_cleanup_prompt");
  const scripts = useDictationScripts();
  // Privacy Mode keeps what is on screen and what was said out of learning.
  const privacy = useConfigValue("privacy_mode");
  const learning = useConfigValue("dictation_learning") && !privacy;
  const learnPunctuation =
    useConfigValue("dictation_learn_punctuation") && !privacy;
  const cleanup = useConfigValue("dictation_cleanup");
  const voiceEdit = useConfigValue("dictation_voice_edit");
  const context = useConfigValue("dictation_context") && !privacy;
  const exclusions = useConfigValue("dictation_context_exclusions");
  const screenVocabulary =
    useConfigValue("dictation_screen_vocabulary") && !privacy;
  const modes = useDictationModes();
  const modeRestore = useConfigValue("dictation_mode_restore");
  const model = useLanguageModel();
  const cleanupModel = useDictationCleanupModel();
  const audioModel = useAudioDictationModel();
  const prewarmCleanup = useDictationCleanupPrewarm();
  const preferences = useCleanupPreferences();
  const weights = useConfigValue("dictation_term_weights");
  const spokenLanguages = useConfigValue("spoken_languages");
  const contextOcr = useConfigValue("dictation_context_ocr");
  // A preset's language, then the one dictation was switched to, replaces
  // the spoken languages for dictation only.
  const preset = useActiveDictationPreset();
  const pinned = useConfigValue("dictation_language") || null;
  const chosen = preset?.language ?? pinned;
  const detected = useSpokenLanguageDetected();
  const languages = chosen ? [chosen] : detected ? [] : spokenLanguages;
  const spoken = useSpokenRules(chosen ?? undefined);
  const suggestLanguage = useLanguageSuggestion();
  const outputRules = useOutputRules(spoken.languages);
  const stopPhrase = useStopPhrase(spoken.languages);
  const sendPhrase = useSendPhrase(spoken.languages);
  const silenceStop = useConfigValue("dictation_silence_stop_seconds");
  const holdHints = useConfigValue("dictation_hold_hints_shown");
  const keepCancelled = useConfigValue("dictation_history_keep_cancelled");
  const sounds = useConfigValue("dictation_sounds");
  const soundSet = useConfigValue("dictation_sound_set");
  const soundVolume = useConfigValue("dictation_sound_volume");
  const hudPosition = useConfigValue("dictation_hud_position");
  const hudFollowPointer = useConfigValue("dictation_hud_follow_pointer");
  const hudBottomGap = useConfigValue("dictation_hud_bottom_gap");
  const hudLook = useHudAppearance();
  const outputMode = useConfigValue("dictation_output_mode");
  const outputFile = useConfigValue("dictation_output_file");
  const addCopiedText = useConfigValue("dictation_add_copied_text");
  const returnToApp = useConfigValue("dictation_return_to_app");
  const translateTo = useConfigValue("dictation_translate_to");
  const answerPanel = useConfigValue("dictation_answer_panel");
  const voiceCommands = useConfigValue("dictation_voice_commands");
  const voiceCommandWord = useConfigValue("dictation_voice_command_word");
  const spokenModeSwitch = useConfigValue("dictation_spoken_mode_switch");
  const voiceEditPreview = useConfigValue("dictation_voice_edit_preview");
  const audio = {
    behavior: useConfigValue("dictation_audio_behavior"),
    duckVolume: useConfigValue("dictation_audio_duck_volume"),
    pauseBrowser: useConfigValue("dictation_audio_pause_browser"),
    speakersOnly: useConfigValue("dictation_audio_speakers_only"),
  };
  const meetingActive = useListener(
    (state) => state.live.status !== "inactive" || state.live.loading,
  );
  const excludeFromMeeting = useConfigValue("meeting_exclude_dictation");
  const { conn } = useSTTConnection("dictation");
  const current = useRef({
    runBatch,
    microphone,
    avoidBluetooth,
    livePreview,
    liveTyping,
    fasterLiveText,
    languages,
    preset,
    chosen,
    suggestLanguage,
    dictionary,
    dictionaryStrength,
    replacements,
    vocabulary,
    fuzzy,
    codeCommands,
    cleanupPrompts,
    cleanupPrompt,
    scripts,
    learning,
    learnPunctuation,
    cleanup,
    voiceEdit,
    spoken,
    context,
    exclusions,
    screenVocabulary,
    contextOcr,
    spokenLanguages,
    modes,
    modeRestore,
    model,
    cleanupModel,
    audioModel,
    prewarmCleanup,
    preferences,
    weights,
    sounds,
    soundSet,
    soundVolume,
    hudPosition,
    hudFollowPointer,
    hudBottomGap,
    hudLook,
    audio,
    meetingActive,
    excludeFromMeeting,
    conn,
    outputMode,
    outputFile,
    addCopiedText,
    returnToApp,
    translateTo,
    answerPanel,
    voiceCommands,
    voiceCommandWord,
    spokenModeSwitch,
    voiceEditPreview,
    outputRules,
    stopPhrase,
    sendPhrase,
    silenceStop,
    keepCancelled,
    holdHints,
  });
  current.current = {
    runBatch,
    microphone,
    avoidBluetooth,
    livePreview,
    liveTyping,
    fasterLiveText,
    languages,
    preset,
    chosen,
    suggestLanguage,
    dictionary,
    dictionaryStrength,
    replacements,
    vocabulary,
    fuzzy,
    codeCommands,
    cleanupPrompts,
    cleanupPrompt,
    scripts,
    learning,
    learnPunctuation,
    cleanup,
    voiceEdit,
    spoken,
    context,
    exclusions,
    screenVocabulary,
    contextOcr,
    spokenLanguages,
    modes,
    modeRestore,
    model,
    cleanupModel,
    audioModel,
    prewarmCleanup,
    preferences,
    weights,
    sounds,
    soundSet,
    soundVolume,
    hudPosition,
    hudFollowPointer,
    hudBottomGap,
    hudLook,
    audio,
    meetingActive,
    excludeFromMeeting,
    conn,
    outputMode,
    outputFile,
    addCopiedText,
    returnToApp,
    translateTo,
    answerPanel,
    voiceCommands,
    voiceCommandWord,
    spokenModeSwitch,
    voiceEditPreview,
    outputRules,
    stopPhrase,
    sendPhrase,
    silenceStop,
    keepCancelled,
    holdHints,
  };

  useMountEffect(() => {
    let disposed = false;
    // The last dictation's wait to see how it was corrected; a newer one,
    // which may land in the same field, replaces it.
    let correction = new AbortController();
    // Speech-to-text hears the Dictionary at its strength; text rules read it all.
    const keywords = (screen?: string[], heard = false) => {
      const {
        dictionary,
        dictionaryStrength,
        replacements,
        learning,
        weights,
      } = current.current;
      return rankDictationKeywords({
        dictionary: heard
          ? heardDictionaryTerms(dictionary || [], dictionaryStrength)
          : dictionary || [],
        replacements: replacements || [],
        weights: (learning && weights) || null,
        screen,
      });
    };
    // A model a mode switched to at the press transcribes its dictation once
    // the selection has reached the connection and the model has loaded.
    const connectedTo = async (
      speech: { provider: string; model: string },
      signal: AbortSignal,
    ) => {
      const deadline = Date.now() + MODEL_SWITCH_MS;
      for (;;) {
        const { conn } = current.current;
        if (conn?.provider === speech.provider && conn.model === speech.model)
          return;
        signal.throwIfAborted();
        if (Date.now() > deadline)
          throw new Error(
            t`The speech model for this app could not be loaded. Choose it in Settings > Transcription to see why.`,
          );
        await new Promise((resolve) => setTimeout(resolve, 100));
      }
    };
    let presentation: Promise<void> = Promise.resolve();
    let status = { phase: "idle", capturing: false, pending: 0 };
    // The capture whose live words the HUD shows, and what makes them.
    let live: {
      id: string;
      stopped: boolean;
      /** Nothing else is inserted while it records. */
      insertsAlone: boolean;
      cancelled: boolean;
      preview: {
        provider: string;
        model: string;
        language: string | null;
      } | null;
      screenTerms: Promise<string[]>;
      /** What a cancelled dictation is kept in the history with. */
      createdAt: string;
      app: Promise<{ name: string; id: string | null } | null>;
      copied: CopiedText | null;
      typer: ReturnType<typeof liveTyper> | null;
      /** The stop phrase that ended it, left off its text. */
      ending: { phrase: StopPhrase | null };
    } | null = null;
    // A dictation that ended with the send phrase waits to press Return:
    // the cancel shortcut, or a dictation shortcut, keeps it from going.
    let sendWaiting = false;
    let hudShown = false;
    // A window reloaded mid-dictation never cleared the native flags: a
    // meeting would keep hearing silence from the microphone, and a call the
    // voice filter instead of the voice.
    void transcription.setMicExcludedForDictation(false).catch(console.error);
    void transcription
      .setVirtualMicrophoneDictating(false)
      .catch(console.error);
    void shortcuts.setProcessing(false).catch(console.error);
    // When the last stop sound played; null while one is still to play.
    let stoppedAt: number | null = null;
    // Keeps the local model loaded while a dictation records; its job lets
    // it go once transcribed, so the model can't be deleted meanwhile.
    let releaseModel = () => {};
    // Dictations whose words were an instruction to edit a selection that
    // could not be carried out: they are not text to type or paste.
    const failedEdits = new WeakSet<object>();
    // Questions for the assistant, answered in its panel instead of typed.
    const answeredInPanel = new WeakSet<object>();
    // Instructions that changed a voice edit's draft in its preview.
    const revisedDraft = new WeakSet<object>();
    // Dictations that were a voice command, run instead of typed.
    const commanded = new WeakSet<object>();
    // Dictations that taught a Dictionary term how it is said.
    const taught = new WeakSet<object>();
    // Written and cleaned by the audio model, so cleanup doesn't run again.
    const cleanedByAudio = new WeakSet<object>();
    // What was said for a voice edit, shown in its preview.
    const editInstructions = new WeakMap<object, string>();
    // Translated after cleanup and replacements, which work on the words as
    // said; a failed translation types them as said, with a notice.
    const translatedText = async (text: string, signal: AbortSignal) => {
      const target = current.current.translateTo;
      if (!target) return text;
      try {
        return await translateDictation({
          model: current.current.cleanupModel,
          text,
          target,
          deadlineMs: current.current.preferences.deadlineMs,
          signal,
        });
      } catch (error) {
        if (!(error instanceof TranslationFailed)) throw error;
        if (!disposed) toast.warning(error.message);
        return text;
      }
    };
    // Dictations "Copy only" left on the clipboard or saved as a note: nothing
    // was typed to learn from, and the HUD says where the text went.
    const copied = new WeakSet<object>();
    let doneLabel: string | null = null;
    // Shown instead of nothing when the last dictation was only a short tap.
    let hint: string | null = null;
    // When the shortcut of the capture in progress went down; null once a
    // double tap locked it.
    let downAt: number | null = null;
    // One at a time, so the HUD sees events in the order they happened.
    let hudEvents: Promise<unknown> = Promise.resolve();
    const sendHud = (event: HudEvent) => {
      const sent = hudEvents.then(() => dictation.hud(event));
      hudEvents = sent.catch(() => {});
      return sent;
    };
    const hud = (event: HudEvent) => {
      if (hudShown) void sendHud(event);
    };
    const onError = (error: unknown) => {
      if (disposed) return;
      const raw = error instanceof Error ? error.message : String(error);
      const message = localizeExternalMessage(raw);
      useDictationStatus.setState({ error: message });
      // A Mac microphone that will not open often needs coreaudiod restarted,
      // which asks for a password, so it is only offered.
      toast.error(
        message,
        platform() === "macos" && isMicrophoneOpenFailure(raw)
          ? { action: restartMacAudioAction() }
          : undefined,
      );
    };
    // Through the speakers a cue would reach the microphone, so it never plays
    // while a meeting records: it would leak into the call and its recording.
    // Resolves when it started playing, or null when it did not play, as
    // when the chosen set has no sound for it.
    const cue = async (sound: DictationCue) => {
      const { sounds, soundSet, soundVolume, meetingActive } = current.current;
      if (disposed || !sounds || meetingActive) return null;
      try {
        const capture = unwrap(await transcription.getCaptureState());
        if (capture !== "inactive") return null;
        const played = await sfx.playCue(
          normalizeSoundSet(soundSet),
          sound,
          soundLevel(soundVolume),
        );
        return played ? Date.now() : null;
      } catch (error) {
        console.error(error);
        return null;
      }
    };
    const frontmostApp = async () => {
      const app = await dictation.frontmostApp();
      return app.status === "ok" ? app.data : null;
    };
    const frontForReturn = () =>
      dictation.dictationReturnTarget().catch(() => null);
    const meetingRecording = async () => {
      if (current.current.meetingActive) return true;
      const capture = await transcription.getCaptureState();
      return capture.status === "error" || capture.data !== "inactive";
    };
    // The send phrase that ends `text` leaves it, and marks its dictation to
    // send once typed.
    const withoutSendPhrase = async (
      text: string,
      context: { sendPhrase: SendPhrase | null; sending: boolean },
    ) => {
      if (!context.sendPhrase) return text;
      const stripped = await dictation
        .stripDictationSendPhrase(text, context.sendPhrase)
        .catch(() => null);
      if (stripped === null) return text;
      context.sending = true;
      return stripped;
    };
    // The stop phrase is said last, so it leaves first and the send phrase
    // before it can still be found at the end.
    const withoutEndingPhrases = async (
      text: string,
      context: {
        ending: { phrase: StopPhrase | null };
        sendPhrase: SendPhrase | null;
        sending: boolean;
      },
    ) =>
      withoutSendPhrase(
        context.ending.phrase
          ? await dictation.stripDictationStopPhrase(
              text,
              context.ending.phrase,
            )
          : text,
        context,
      );
    // While a spoken send waits, the cancel shortcut is taken as during a
    // capture, unless one has started meanwhile and holds it already.
    const waitToSend = (waiting: boolean) => {
      sendWaiting = waiting;
      if (waiting && !disposed)
        hud({
          type: "notice",
          text: t`Sending in 2 seconds. Press Escape to cancel.`,
        });
      presentation = presentation
        .then(async () => {
          if (status.capturing || disposed) return;
          unwrap(await shortcuts.setActive(waiting, false));
        })
        .catch(onError);
    };
    const cancelSend = () => {
      sendWaiting = false;
      void dictation.cancelDictationSend().catch(console.error);
    };
    // A cancelled capture's audio goes to the history, to transcribe later.
    const keepCancelledAudio = async (
      kept: { filePath: string; durationMs: number },
      capture: NonNullable<typeof live>,
    ) => {
      let claimed = false;
      try {
        if (kept.durationMs >= MIN_KEPT_CANCELLED_MS) {
          ({ audioKept: claimed } = await recordDictation({
            id: crypto.randomUUID(),
            createdAt: capture.createdAt,
            durationMs: kept.durationMs,
            targetApp: await capture.app,
            provider: null,
            model: null,
            language: null,
            rawText: "",
            finalText: "",
            inserted: false,
            audioPath: kept.filePath,
            cancelled: true,
          }));
        }
      } catch (error) {
        console.error("[dictation] cancelled dictation not kept", error);
      }
      if (!claimed)
        await dictation
          .discardRecording(kept.filePath)
          .then(unwrap)
          .catch(console.error);
    };
    // The window that ran these reloaded or closed: the recording is let go,
    // and what was said goes to the history, to transcribe later, unless its
    // app is unknown and might be one kept out of it.
    const keepOrphans = async ({
      orphans,
      recordingOwner,
    }: DictationAttached) => {
      const recorded = recordingOwner
        ? await dictation.cancelRecordingKeepingAudio(recordingOwner)
        : null;
      const stillRecording = recorded?.status === "ok" ? recorded.data : null;
      for (const [index, orphan] of orphans.entries()) {
        const { id, createdAt, recording, targeted, app } = orphan;
        // Only the last can be the capture that still recorded.
        const audio =
          recording ?? (index === orphans.length - 1 ? stillRecording : null);
        if (!audio) continue;
        const { audioKept } =
          targeted && audio.durationMs >= MIN_KEPT_CANCELLED_MS
            ? await recordDictation({
                id,
                createdAt,
                durationMs: audio.durationMs,
                targetApp: app,
                provider: null,
                model: null,
                language: null,
                rawText: "",
                finalText: "",
                inserted: false,
                audioPath: audio.filePath,
              }).catch(() => ({ audioKept: false }))
            : { audioKept: false };
        if (!audioKept) await dictation.discardRecording(audio.filePath);
      }
    };
    // A chosen microphone that recorded only silence: later dictations use
    // the system default instead, until another microphone is chosen.
    let silentMicrophone: string | null = null;
    // An earlier mount in this window lets go of its dictations first.
    const earlier = lifecycle;
    const controller = new DictationController({
      attach: () =>
        earlier.then(async () => unwrap(await dictation.attachDictation(id))),
      onOrphans: async (attached) => {
        if (attached.orphans.length === 0) return;
        void dictation.hud({ type: "cancelled" }).catch(console.error);
        await keepOrphans(attached).catch(console.error);
      },
      start: async (signal, press, request: DictationRequest | undefined) => {
        // The press, which the open microphone's pre-roll counts back from.
        const pressedAtMs = Date.parse(press.createdAt);
        const print = request?.print;
        // First, while the app being dictated into is still in front.
        const app = frontmostApp().catch(() => null);
        void app.then((front) => controller.target(press.id, front));
        void app.then((front) =>
          runUserHook("before_dictation", { app: front?.name ?? null }),
        );
        const { modes, modeRestore } = current.current;
        const rules = modeRules(modes);
        // The mode the app or website in front chooses; none keeps yours.
        const mode = rules.length
          ? dictation
              .readDictationMode(rules)
              .then((id) => modes.find((mode) => mode.id === id) ?? null)
              .catch(() => null)
          : Promise.resolve(null);
        // A printed dictation goes back to the CLI, never into an app, and a
        // voice memo goes into a new note.
        const kind = print ? "dictation" : press.kind;
        const memo = kind === "memo";
        // "file" writes each dictation to a file instead of an app, as
        // "copy" sends it to the clipboard.
        const copyOnly =
          !print &&
          !memo &&
          (current.current.outputMode === "copy" ||
            (current.current.outputMode === "file" &&
              current.current.outputFile.trim() !== ""));
        const typed = !print && !memo && !copyOnly;
        // Only a hands-free dictation ends by voice: Tap and Double tap from
        // the start, Hold or double-tap once its double tap locks it. One that
        // its stop phrase ended has the phrase left off its text.
        const stopPhrase =
          request?.mode === "hold" ? null : current.current.stopPhrase;
        const ending: { phrase: StopPhrase | null } = { phrase: null };
        const output = current.current.outputRules;
        // The app in front now, which its text goes back to.
        const returning: Promise<ReturnTarget | null> | null =
          current.current.returnToApp && typed ? frontForReturn() : null;
        const sendPhrase = typed ? current.current.sendPhrase : null;
        const {
          learning,
          learnPunctuation,
          cleanup,
          voiceEdit,
          spoken,
          context,
          screenVocabulary,
          exclusions,
          preferences,
        } = current.current;
        const { fuzzy, codeCommands } = current.current;
        const options: Promise<RefineOptions> = Promise.all([mode, app]).then(
          ([mode, app]) => {
            const chosen = withMode(
              {
                cleanup,
                voiceEdit: voiceEdit && !print && !memo,
                context,
                replacements: current.current.replacements || [],
                vocabulary: current.current.vocabulary,
                fuzzy,
                spoken: {
                  ...spoken,
                  code: codeCommandsOn({ enabled: codeCommands, mode, app }),
                },
                ...preferences,
              },
              mode,
            );
            // Its own shortcut cleans this dictation up whatever is set.
            return kind === "cleanup" ? { ...chosen, cleanup: true } : chosen;
          },
        );
        // A model on this computer loads while the words are spoken.
        void options
          .then((chosen) => {
            if (
              !print &&
              kind !== "raw" &&
              (chosen.cleanup || chosen.voiceEdit)
            )
              current.current.prewarmCleanup();
          })
          .catch(() => {});
        const operationId = crypto.randomUUID();
        const { moreContext } = preferences;
        // What the field held before dictating, read natively only for the
        // options that need it and only where its privacy allows.
        const read =
          (learning ||
            learnPunctuation ||
            voiceEdit ||
            context ||
            screenVocabulary ||
            moreContext.selection) &&
          !memo
            ? dictation
                .readDictationField({
                  operationId,
                  context: context || screenVocabulary,
                  selection: voiceEdit,
                  exclusions,
                  selectedText: moreContext.selection,
                  ocr: current.current.contextOcr,
                  languages: current.current.spokenLanguages,
                })
                .catch(() => null)
            : Promise.resolve(null);
        // The clipboard and recent dictations, only for a dictation whose
        // cleanup or voice edit reads them: a raw one, a memo and a printed
        // one never do.
        const extra = options
          .then((options) =>
            readMoreContext(moreContext, {
              used:
                kind !== "raw" &&
                !print &&
                !memo &&
                (options.cleanup || options.voiceEdit),
              exclusions,
            }),
          )
          .catch(() => null);
        const field =
          learning || learnPunctuation
            ? read.then((read) => read?.text ?? null)
            : Promise.resolve(null);
        // Heard by speech-to-text for this dictation only, never kept.
        const screenTerms = screenVocabulary
          ? read.then(
              (read) => read?.context?.terms.slice(0, MAX_SCREEN_TERMS) ?? [],
            )
          : Promise.resolve([]);
        const {
          microphone: chosenMicrophone,
          avoidBluetooth,
          livePreview,
          liveTyping,
          fasterLiveText,
          conn,
          languages,
          audio,
          hudPosition,
          hudFollowPointer,
          hudBottomGap,
          hudLook,
        } = current.current;
        useDictationStatus.setState({ error: null });
        const meeting = meetingRecording().catch(() => true);
        if (platform() === "macos") {
          const permission = unwrap(
            await permissions.checkPermission("microphone"),
          );
          if (permission !== "authorized")
            throw new Error(
              t`Enable microphone permission in Settings > Privacy and permissions before dictating.`,
            );
        }
        signal.throwIfAborted();
        // Ahead of the microphone, so the cue answers the press.
        const started = cue("start");
        // Copied text, and a memo, need no field to go into.
        if (typed) unwrap(await dictation.checkInsertion());
        // Chosen now, before anything records, so this dictation is the
        // first one the mode's model transcribes. The connection still names
        // the model in use until the switch reaches it, so it previews
        // nothing.
        const speech =
          modes.some((mode) => mode.presetId) || modeRestore
            ? await mode
                .then(switchModelForDictation)
                .catch((error: unknown) => {
                  console.error("[dictation] mode model", error);
                  return null;
                })
            : null;
        signal.throwIfAborted();
        // A self-hosted server may take one live connection at a time: a
        // second one would cut off the meeting's transcript, or contend with
        // an earlier dictation still finishing or transcribing there. This
        // dictation is then transcribed when its turn comes.
        const listen =
          conn &&
          !speech &&
          !(
            isLocalServer(conn.baseUrl) &&
            (status.pending > 0 || (await meeting))
          )
            ? {
                baseUrl: conn.baseUrl,
                params: {
                  model: conn.model,
                  channels: 1,
                  sample_rate: 16000,
                  languages: languages || [],
                  keywords: await keywords(undefined, true),
                  keyword_boost: dictionaryKeywordBoost(
                    current.current.dictionaryStrength,
                  ),
                  num_speakers: 1,
                  min_speakers: null,
                  max_speakers: null,
                  custom_query: null,
                },
              }
            : null;
        // An on-device model without live text transcribes a long dictation
        // a piece at a time while it records, so the stop waits for less.
        // With the live preview on, it also previews the words as they are
        // spoken.
        const pieces =
          conn &&
          listen &&
          getBatchProvider(conn.provider, conn.model) === "whispercpp"
            ? { ...listen, liveText: livePreview }
            : null;
        const preview =
          conn && listen && !pieces
            ? {
                ...listen,
                provider: conn.provider,
                apiKey: conn.apiKey,
                stopPhrase,
                faster: fasterLiveText,
              }
            : null;
        // Muting or pausing would silence the call a meeting records.
        const environment = (await meeting)
          ? null
          : {
              config: recordingEnvironmentConfig({
                ...audio,
                available: dictationAudioBehaviors({
                  os: platform(),
                  appStore: isAppStoreBuild(),
                }),
              }),
              delayMs: await started.then((cueStarts) =>
                cueStarts === null
                  ? 0
                  : Math.max(0, cueStarts + START_CUE_MS - Date.now()),
              ),
            };
        signal.throwIfAborted();
        // The HUD is on screen before the microphone opens. It is only a cue:
        // when it can't show, the dictation goes on without it.
        const shown = await sendHud({
          type: "started",
          position: hudPositionBesideAnnotate(
            normalizeHudPosition(hudPosition, platform()),
            useAnnotateStatus.getState().phase !== "idle",
          ),
          followPointer: hudFollowPointer,
          bottomGap: normalizeHudBottomGap(hudBottomGap),
          ...(hudLook && { appearance: hudLook }),
        });
        if (shown.status === "ok") hudShown = true;
        else console.error("Dictation indicator could not show:", shown.error);
        signal.throwIfAborted();
        // Loads while it records, so the stop transcribes at once. Taken once
        // nothing but the microphone can still fail the start.
        releaseModel();
        const heldModel = holdLocalModelUntilReleased(speech ?? conn);
        releaseModel = heldModel;
        // Text copied while it records, added after the words when that is on.
        const copied: CopiedText | null =
          current.current.addCopiedText && (typed || copyOnly) && !memo
            ? { watch: watchCopiedDuring(), items: [] }
            : null;
        const typer =
          liveTyping && livePreview && typed && !copyOnly && !memo
            ? // On macOS most apps can't, so earlier dictations wait only once
              // this one does.
              platform() === "macos"
              ? liveTyper((typing) => {
                  capture.insertsAlone = typing || copied !== null;
                  pauseInsertions();
                })
              : liveTyper()
            : null;
        const capture = {
          id: press.id,
          stopped: false,
          typer,
          // An earlier dictation's text would land among the words typed
          // live, or its paste count as text copied meanwhile.
          insertsAlone:
            (typer !== null && platform() === "linux") || copied !== null,
          cancelled: false,
          preview: conn &&
            (preview || pieces) && {
              provider: conn.provider,
              model: conn.model,
              language: (languages || []).join(",") || null,
            },
          screenTerms,
          createdAt: new Date(pressedAtMs).toISOString(),
          app,
          copied,
          ending,
        };
        live = capture;
        pauseInsertions();
        // A start from the CLI may name a microphone for this one dictation.
        if (silentMicrophone !== null && silentMicrophone !== chosenMicrophone)
          silentMicrophone = null;
        const microphone =
          request?.microphone ??
          (silentMicrophone !== null ? null : chosenMicrophone);
        try {
          unwrap(
            await dictation.startSystemRecording(
              microphone || null,
              id,
              preview,
              new Channel<RecordingUpdate>((update) => {
                if (update.type === "ended") {
                  if (capture.stopped)
                    void cue("stop").then((at) => {
                      if (at !== null) stoppedAt = at;
                    });
                  else if (capture.cancelled) void cue("cancel");
                  return;
                }
                // The microphone failed: what it recorded is kept, stopped
                // as if the shortcut had been released.
                if (update.type === "interrupted") {
                  if (!disposed && !signal.aborted && live === capture)
                    controller.release();
                  return;
                }
                if (update.type === "microphoneSilent") {
                  if (!disposed && !signal.aborted && live === capture) {
                    // A chosen microphone that hears nothing gives way to the
                    // system default from the next dictation on.
                    const fallingBack =
                      !!microphone && microphone === chosenMicrophone;
                    if (fallingBack) silentMicrophone = microphone ?? null;
                    hud({
                      type: "notice",
                      text: fallingBack
                        ? t`${microphone} seems muted. Your next dictations use the system default microphone.`
                        : t`Your microphone seems muted. Check its mute switch or input volume.`,
                    });
                  }
                  return;
                }
                if (update.type === "stopPhrase" || update.type === "silence") {
                  if (!disposed && !signal.aborted && live === capture)
                    controller.endHeard(
                      capture.id,
                      update.type === "stopPhrase" ? stopPhrase : null,
                    );
                  return;
                }
                if (update.type === "endingSoon") {
                  if (!disposed && live === capture) {
                    const minutes = Math.max(
                      1,
                      Math.round(update.secondsLeft / 60),
                    );
                    hud({
                      type: "notice",
                      text: t`Recording stops in ${minutes} min`,
                    });
                  }
                  return;
                }
                // The time limit: what it recorded is kept, stopped as if the
                // shortcut had been released.
                if (update.type === "timeLimit") {
                  if (!disposed && !signal.aborted && live === capture) {
                    toast.warning(
                      t`This dictation reached the time limit and was stopped.`,
                    );
                    controller.release();
                  }
                  return;
                }
                if (
                  disposed ||
                  !livePreview ||
                  update.type !== "transcript" ||
                  signal.aborted ||
                  live !== capture
                )
                  return;
                const tentative =
                  update.text && update.partial
                    ? ` ${update.partial}`
                    : update.partial;
                hud({ type: "preview", stable: update.text, tentative });
                if (update.text || tentative)
                  capture.typer?.type(update.text, tentative);
              }),
              environment,
              {
                pressedAtMs,
                // The open microphone may hear it, and silences it unless
                // someone talks over it.
                startCue: await started.then((cueStarts) =>
                  cueStarts === null
                    ? null
                    : { startMs: cueStarts, endMs: cueStarts + START_CUE_MS },
                ),
              },
              avoidBluetooth,
              pieces,
              current.current.silenceStop > 0
                ? Math.round(current.current.silenceStop * 1_000)
                : null,
            ),
          );
        } catch (error) {
          copied?.watch.stop();
          releaseModel();
          if (live === capture) live = null;
          pauseInsertions();
          throw error;
        }
        return {
          copied,
          app,
          mode,
          field,
          read,
          extra,
          options,
          operationId,
          exclusions,
          copyOnly,
          memo,
          sendPhrase,
          // Whether its text ended with the send phrase, once refined.
          sending: false,
          print: print ?? null,
          request,
          returning,
          speech,
          screenTerms,
          ending,
          output,
          liveTyper: capture.typer,
          releaseModel: heldModel,
        };
      },
      stop: async (phrase) => {
        const capture = live;
        if (capture) capture.ending.phrase = phrase;
        // Its job holds the model now, until transcribed.
        releaseModel = () => {};
        live = null;
        pauseInsertions();
        // The stop cue plays once the recording has ended and any audio it
        // quieted is back.
        if (capture) capture.stopped = true;
        if (capture?.copied) capture.copied.items = capture.copied.watch.stop();
        stoppedAt = null;
        const recorded = unwrap(await dictation.stopRecording(id));
        if (recorded.interrupted && !disposed)
          toast.warning(
            t`The microphone stopped. Transcribing what was recorded.`,
          );
        // A live connection hears only the terms it opened with, before the
        // window was read, so the window's names need the whole recording.
        const onScreen = capture
          ? (await capture.screenTerms).length > 0
          : false;
        return {
          filePath: recorded.filePath,
          durationMs: recorded.durationMs,
          speech: recorded.speech,
          transcript:
            recorded.transcript != null && capture?.preview && !onScreen
              ? {
                  text: await dictation.dropDictationGhostText(
                    recorded.transcript,
                    recorded.speech,
                  ),
                  ...capture.preview,
                }
              : null,
        };
      },
      cancel: async () => {
        releaseModel();
        const capture = live;
        void capture?.typer?.finish(null);
        // Like the stop cue, it plays once quieted audio is back.
        if (capture) capture.cancelled = true;
        capture?.copied?.watch.stop();
        live = null;
        pauseInsertions();
        if (!capture || !current.current.keepCancelled) {
          unwrap(await dictation.cancelRecording(id));
          return;
        }
        const kept = unwrap(await dictation.cancelRecordingKeepingAudio(id));
        if (kept) void keepCancelledAudio(kept, capture);
      },
      transcribe: async (
        { filePath, speech = "unconfirmed" },
        signal,
        context,
      ) => {
        if (context.speech) await connectedTo(context.speech, signal);
        // The experimental multimodal mode: one audio-model call instead of
        // speech-to-text plus cleanup. A voice memo (kept as said), a voice
        // edit (the words are an instruction) or any failure goes the usual
        // way.
        const { audioModel } = current.current;
        if (
          audioModel &&
          !context.memo &&
          !context.speech &&
          !(await context.read)?.selectedText
        ) {
          try {
            const prompt = chooseCleanupPrompt({
              prompts: current.current.cleanupPrompts,
              active: current.current.cleanupPrompt,
              mode: await context.mode,
            });
            const cleaned = await transcribeWithAudioModel({
              model: audioModel.model,
              path: filePath,
              system: audioDictationSystemPrompt({
                languages: current.current.languages,
                terms: await keywords(await context.screenTerms, true),
                instructions: prompt?.prompt,
              }),
              signal,
              deadlineMs: AUDIO_MODEL_DEADLINE_MS,
            });
            if (cleaned) {
              cleanedByAudio.add(context);
              return {
                text: cleaned,
                provider: audioModel.provider,
                model: audioModel.modelId,
                language: null,
              };
            }
          } catch (error) {
            signal.throwIfAborted();
            console.error("[dictation] audio model", error);
          }
        }
        let text = "";
        let reported: string | null = null;
        // Shorter to send, and no long silence for the model to fill in.
        const shortened = await dictation
          .skipLongPauses(filePath)
          .then(unwrap)
          .catch((error: unknown) => {
            console.error("[dictation] skip long pauses", error);
            return null;
          });
        const used = await current.current
          .runBatch(shortened ?? filePath, {
            signal,
            deferAudioFinalization: true,
            notifyOnCompletion: false,
            numSpeakers: 1,
            keywords: await keywords(await context.screenTerms, true),
            languages: current.current.chosen
              ? [current.current.chosen]
              : undefined,
            handlePersist: (words, language) => {
              reported = language;
              text = words
                .slice()
                .sort((a, b) => a.start_ms - b.start_ms)
                .map((word) => word.text)
                .join("")
                .replace(/\s+/gu, " ")
                .trim();
            },
          })
          .finally(() => {
            if (shortened)
              void dictation
                .discardRecording(shortened)
                .then(unwrap)
                .catch(console.error);
          });
        current.current.suggestLanguage(text, reported);
        return {
          text: await dictation.dropDictationGhostText(text, speech),
          provider: used.provider,
          model: used.model,
          language: used.languages.join(",") || null,
        };
      },
      refine: async (heard, context, signal) => {
        const text = await withoutEndingPhrases(heard, context);
        if (!disposed && !context.print)
          useDictationStatus.setState({ lastHeard: text });
        // Saying a Dictionary term being taught is kept as how the model
        // hears it, never typed.
        if (!context.memo && !context.print && takeTaughtDictation(text)) {
          taught.add(context);
          return { text, edit: false };
        }
        const command =
          current.current.voiceCommands && !context.memo && !context.print
            ? await readVoiceCommand(text, current.current.voiceCommandWord)
            : null;
        if (command) {
          commanded.add(context);
          void runVoiceCommand(command).catch((error: unknown) =>
            toast.error(String(error)),
          );
          return { text, edit: false };
        }
        // A mode's spoken word said first chooses that mode for this
        // dictation, over the one of the app in front.
        const spokenSwitch =
          current.current.spokenModeSwitch && !context.memo
            ? spokenMode(text, current.current.modes)
            : null;
        const mode = spokenSwitch?.mode ?? (await context.mode);
        const words = spokenSwitch?.text ?? text;
        // Read as the text arrives, so a prompt switched to while recording
        // rewrites this dictation. A voice memo is saved as said.
        const prompt = context.memo
          ? null
          : chooseCleanupPrompt({
              prompts: current.current.cleanupPrompts,
              active: current.current.cleanupPrompt,
              mode,
            });
        // With a voice edit's draft open, what is said next changes it.
        if (
          current.current.voiceEditPreview &&
          hasVoiceEditDraft() &&
          !context.memo &&
          !context.print
        ) {
          revisedDraft.add(context);
          void reviseVoiceEditDraft(text);
          return { text, edit: false };
        }
        // A question for the assistant is answered in its panel, never typed.
        const question =
          current.current.answerPanel && !context.memo && !context.print
            ? assistantQuestion(text, current.current.preferences.assistantName)
            : null;
        if (question) {
          const [field, extra] = await Promise.all([
            context.read,
            context.extra,
          ]);
          answeredInPanel.add(context);
          void askInAnswerPanel({
            question,
            model: current.current.model,
            selection: field?.selectedText,
            clipboard: extra?.clipboard,
          }).catch((error: unknown) => toast.error(String(error)));
          return { text, edit: false };
        }
        try {
          const refined = await refineTranscript({
            operationId: context.operationId,
            text: words,
            terms: await keywords(),
            options: {
              ...(spokenSwitch
                ? withMode(await context.options, spokenSwitch.mode)
                : await context.options),
              prompt: prompt?.prompt,
            },
            field: await context.read,
            models: {
              // Already cleaned: only the spoken commands and replacements run.
              cleanup: cleanedByAudio.has(context)
                ? null
                : current.current.cleanupModel,
              edit: current.current.model,
            },
            signal,
            extraContext: extraContext(await context.extra, await context.read),
          });
          if (refined.notice && !disposed) toast.warning(refined.notice);
          if (refined.edit) editInstructions.set(context, text);
          if (refined.edit || context.memo) return refined;
          const translated = await translatedText(refined.text, signal);
          const scripted = await runDictationScripts(
            translated,
            current.current.scripts,
            {
              app: (await context.app)?.name ?? null,
              language: current.current.chosen ?? null,
            },
          );
          signal.throwIfAborted();
          void showDictationChanges(text, scripted).catch(console.error);
          const finished = await finishDictationOutput(
            scripted,
            context.output,
          ).catch((error: unknown) => {
            console.error("[dictation] signature and clipboard", error);
            return scripted;
          });
          return {
            ...refined,
            text: withCopiedText(finished, await copiedFor(context)),
          };
        } catch (error) {
          if (error instanceof VoiceEditFailed) failedEdits.add(context);
          throw error;
        }
      },
      asHeard: withoutEndingPhrases,
      insert: async (text, { context, edit }) => {
        // The words typed live become the dictation's text in place; any
        // other ending takes them out of the field first. Words left there
        // because someone typed meanwhile are followed by the rest.
        let rest: string | null = null;
        if (context.liveTyper) {
          const typedLive =
            !edit &&
            !answeredInPanel.has(context) &&
            !commanded.has(context) &&
            !taught.has(context) &&
            !revisedDraft.has(context) &&
            !context.print &&
            !context.request?.send &&
            !context.sending;
          const ended = await context.liveTyper.finish(typedLive ? text : null);
          if (ended.placed) return text;
          if (typedLive && ended.rest !== null && ended.rest !== text) {
            if (!ended.rest.trim()) return text;
            rest = ended.rest;
          }
        }
        if (taught.has(context)) {
          doneLabel = t`Pronunciation learned`;
          copied.add(context);
          return text;
        }
        if (commanded.has(context)) {
          doneLabel = t`Voice command`;
          copied.add(context);
          return text;
        }
        if (answeredInPanel.has(context)) {
          doneLabel = t`Answered in a panel`;
          copied.add(context);
          return text;
        }
        if (revisedDraft.has(context)) {
          doneLabel = t`Draft changed`;
          copied.add(context);
          return text;
        }
        // A voice edit waits in its preview, to be changed further and
        // written over the selection only once confirmed.
        if (edit && current.current.voiceEditPreview) {
          const [field, options, returning] = await Promise.all([
            context.read,
            context.options,
            context.returning ?? frontForReturn(),
          ]);
          await openVoiceEditPreview({
            original: field?.selection ?? "",
            draft: text,
            instruction: editInstructions.get(context) ?? "",
            fingerprint: field?.fingerprint ?? null,
            exclusions: context.exclusions,
            returnTo: returning ?? null,
            revise: (draft, instruction, signal) =>
              reviseDraft({
                draft,
                instruction,
                field,
                options,
                models: {
                  cleanup: current.current.cleanupModel,
                  edit: current.current.model,
                },
                signal,
              }),
          });
          doneLabel = t`Draft in a panel`;
          copied.add(context);
          return text;
        }
        const toFile =
          current.current.outputMode === "file" &&
          current.current.outputFile.trim() !== "";
        doneLabel = context.copyOnly
          ? toFile
            ? t`Saved to file`
            : t`Copied`
          : context.memo
            ? t`Saved as a note`
            : null;
        if (context.print) return text;
        if (context.copyOnly && toFile) {
          await appendDictationToFile(current.current.outputFile.trim(), text);
          copied.add(context);
          return text;
        }
        if (context.copyOnly) {
          await copyDictation(text);
          copied.add(context);
          return text;
        }
        if (context.memo) {
          await saveVoiceMemo(text);
          copied.add(context);
          return text;
        }
        const fingerprint = edit ? (await context.read)?.fingerprint : null;
        // A rewritten selection is read before anything is sent; the send
        // phrase sends anywhere, after a wait that can be cancelled.
        const asked = context.request?.send === true;
        const spoken = context.sending && !edit && !asked;
        const send = edit
          ? null
          : spoken
            ? { apps: [], delayMs: SPOKEN_SEND_DELAY_MS }
            : await sendAfterInsert(asked).catch(() => null);
        if (spoken) waitToSend(true);
        try {
          const inserted = unwrap(
            await dictation.insertDictation(
              rest ?? text,
              fingerprint
                ? { type: "replaceSelection", fingerprint }
                : { type: "fit" },
              context.exclusions,
              send,
              await context.returning,
            ),
          );
          if (inserted.noField) {
            await copyDictation(text);
            copied.add(context);
            rememberInsertion(null);
            const label = t`No text field, so it was copied to the clipboard`;
            // The indicator is the next dictation's while one records.
            if (status.capturing) hud({ type: "notice", text: label });
            else doneLabel = label;
            return text;
          }
          // A rewritten selection can't be undone by erasing it.
          rememberInsertion(edit ? null : inserted.text);
          return rest === null ? inserted.text : text;
        } finally {
          if (spoken) waitToSend(false);
          await keepOnClipboard(text).catch(console.error);
        }
      },
      discard: async (path) => {
        unwrap(await dictation.discardRecording(path));
      },
      onJobFinished: async (job) => {
        job.context.releaseModel();
        // A dictation that ended without inserting leaves no words typed live.
        if (!job.inserted) void job.context.liveTyper?.finish(null);
        const { print } = job.context;
        print?.settle(printResult(job));
        hint = null;
        if (
          !job.inserted &&
          !job.cancelled &&
          job.error === null &&
          !status.capturing &&
          normalizeHudPosition(current.current.hudPosition, platform()) !==
            "hidden" &&
          wantsHoldHint({
            mode: job.context.request?.mode ?? "tap",
            heldMs: job.context.request?.heldMs ?? null,
            shown: current.current.holdHints,
          })
        ) {
          hint = t`Hold the shortcut while you speak`;
          void setSettingValue(
            "dictation_hold_hints_shown",
            current.current.holdHints + 1,
          ).catch(console.error);
        }
        if (job.cancelled) {
          void cue("cancel");
          if (
            !(current.current.keepCancelled || job.keepAudio) ||
            !job.audioPath
          )
            return { claimedAudio: false };
          return recordDictation({
            id: job.id,
            createdAt: job.createdAt,
            durationMs: job.durationMs,
            targetApp: await job.context.app,
            provider: null,
            model: null,
            language: null,
            rawText: "",
            finalText: "",
            inserted: false,
            audioPath: job.audioPath,
            cancelled: true,
          })
            .then(({ audioKept }) => ({ claimedAudio: audioKept }))
            .catch((error: unknown) => {
              console.error("[dictation] history", error);
              return { claimedAudio: false };
            });
        }
        if (
          job.error === null &&
          job.finalText &&
          !failedEdits.has(job.context)
        ) {
          const front = job.context.memo ? null : await job.context.app;
          runUserHook("after_dictation", {
            text: job.finalText,
            app: front?.name ?? null,
          });
        }
        if (job.inserted && !print) {
          // While the next dictation records, its microphone would hear it.
          if (!status.capturing && donePlays(stoppedAt, Date.now()))
            void cue("done");
          void recordUsedTerms(job.finalText);
          if (!copied.has(job.context)) {
            correction.abort();
            correction = new AbortController();
            void watchCorrection({
              start: job.context.field,
              inserted: job.finalText,
              readField: readDictationField,
              signal: correction.signal,
            }).catch(console.error);
          }
        } else if (job.error !== null) {
          void cue("error");
        }
        try {
          const { audioKept } = await recordDictation({
            id: job.id,
            createdAt: job.createdAt,
            durationMs: job.durationMs,
            targetApp: job.context.memo
              ? { name: t`Voice memo`, id: null }
              : await job.context.app,
            provider: job.provider,
            model: job.model,
            language: job.language,
            rawText: job.rawText,
            finalText: failedEdits.has(job.context) ? "" : job.finalText,
            inserted: job.inserted && !print,
            audioPath: job.audioPath,
            raw: job.raw,
            transcribeMs: job.transcribeMs,
            refineMs: job.refineMs,
          });
          return { claimedAudio: audioKept };
        } catch (error) {
          console.error("[dictation] history", error);
          throw new Error(t`Could not save this dictation to your history.`);
        }
      },
      onCaptureDropped: (request) =>
        request?.print?.settle({
          type: "failed",
          code: "cancelled",
          message: "The dictation ended before anything was recorded.",
        }),
      // The next dictation can only type live once this one let go.
      onJobDropped: (context) => void context.liveTyper?.finish(null),
      onTranscript: (lastTranscript) => {
        if (!disposed) useDictationStatus.setState({ lastTranscript });
      },
      onError,
      // Escape is taken from other apps for a dictation that can still be
      // cancelled, though it no longer records.
      onProcessing: (cancellable) => {
        presentation = presentation
          .then(async () => {
            unwrap(await shortcuts.setProcessing(cancellable && !disposed));
          })
          .catch(onError);
      },
      onStatus: (next, outcome, failure, byShortcut) => {
        const previous = status;
        status = next;
        if (!disposed) useDictationStatus.setState(next);
        // A capture that ends while still starting has failed to start,
        // unless it was cancelled.
        if (
          previous.phase === "starting" &&
          !next.capturing &&
          outcome === "failed"
        )
          void cue("error");
        // A capture shows recording over any pending jobs; once it ends the
        // jobs show processing, and the last one to finish shows how it went.
        if (next.phase !== previous.phase) {
          if (next.phase === "transcribing") hud({ type: "processing" });
          if (next.phase === "idle") {
            hud(
              outcome === "cancelled" && hint
                ? { type: "hint", text: hint }
                : outcome === "completed" && doneLabel
                  ? { type: "copied", label: doneLabel }
                  : outcome === "failed"
                    ? { type: "failed", reason: failureReason(failure) }
                    : { type: outcome },
            );
            hint = null;
            hudShown = false;
          }
        }
        // A capture takes Escape from other apps as long as it is in progress.
        if (next.capturing === previous.capturing) return;
        // A meeting recording meanwhile hears silence from the microphone the
        // dictation uses, and keeps the call audio.
        void transcription
          .setMicExcludedForDictation(
            next.capturing && current.current.excludeFromMeeting,
          )
          .catch(console.error);
        // A call that uses Librelog Microphone hears the voice filter instead.
        void transcription
          .setVirtualMicrophoneDictating(next.capturing)
          .catch(console.error);
        presentation = presentation
          .then(async () => {
            try {
              unwrap(
                await shortcuts.setActive(
                  next.capturing && !disposed,
                  byShortcut,
                ),
              );
            } catch (error) {
              onError(error);
            }
          })
          .catch(onError);
      },
    });
    const cancel = () => {
      void controller.cancel();
      void stopTranscription(id).catch(onError);
    };
    const run = (
      command: DictationCommand,
      print?: DictationPrint,
      microphone?: string | null,
    ) =>
      // Started from the CLI, it records until a stop, as Tap does.
      controller.control(command, {
        handsFree: true,
        request: { mode: "tap", microphone: microphone ?? null, print },
      });
    // A shortcut being recorded in Settings would take the paste's keys, and
    // the text would land in Settings.
    let insertionsPaused: boolean | null = null;
    const pauseInsertions = () => {
      const paused =
        useDictationStatus.getState().capturingShortcut ||
        live?.insertsAlone === true;
      if (paused === insertionsPaused) return;
      insertionsPaused = paused;
      controller.pauseInsertions(paused);
    };
    pauseInsertions();
    const unsubscribePause = useDictationStatus.subscribe(pauseInsertions);
    useDictationStatus.setState({
      cancel,
      control: {
        run,
        stopHeard: (phrase) => {
          if (!disposed && live) controller.endHeard(live.id, phrase);
        },
        abandon: (print) =>
          controller.abandon((request) => request?.print === print),
      },
    });
    setSession({
      onShortcut: ({ type, kind, mode }) => {
        // A new dictation keeps a waiting Return from going. While nothing
        // starts or records, the shortcuts are taken only to keep it from
        // going; a release still reaches the dictation it ends.
        if (sendWaiting) {
          if (type === "pressed") cancelSend();
          else if (
            !status.capturing &&
            type !== "released" &&
            type !== "releasedToSend"
          ) {
            if (type !== "cancelAsked") cancelSend();
            return;
          } else if (type === "cancelled") cancelSend();
        }
        if (type === "pressed") {
          downAt = Date.now();
          controller.press({
            kind,
            handsFree: isHandsFree(mode),
            byShortcut: true,
            request: { mode, microphone: null },
          });
        } else if (type === "released") {
          const heldMs = downAt === null ? undefined : Date.now() - downAt;
          controller.release((request) => {
            request.heldMs = heldMs;
          });
        } else if (type === "releasedToSend")
          controller.release((request) => {
            request.send = true;
          });
        else if (type === "handsFree") {
          downAt = null;
          controller.lockHandsFree();
        } else if (type === "cancelAsked")
          hud({
            type: "notice",
            text: t`Press again to discard this dictation`,
          });
        else if (type === "discarded") void controller.cancelCapture();
        else controller.cancelLast();
      },
      stopCapture: async () => {
        await controller.cancelCapture();
        await presentation;
      },
      onError,
    });

    return () => {
      disposed = true;
      unsubscribePause();
      correction.abort();
      cancel();
      releaseModel();
      useDictationStatus.setState({
        ready: false,
        phase: "idle",
        capturing: false,
        pending: 0,
        cancel: null,
        control: null,
      });
      lifecycle = lifecycle
        .then(async () => {
          await controller.cancel();
          await presentation;
        })
        .catch(() => {});
    };
  });

  if (!session || released) return null;
  return (
    <ShortcutRegistration
      key={`${JSON.stringify(configured)}:${kinds.join()}:${cancelKeys.join()}:${retry}`}
      shortcuts={configured}
      kinds={kinds}
      cancel={cancelKeys}
      dictation={session}
    />
  );
}

// Registered again whenever the shortcuts, their modes, the cancel shortcut
// or a retry change, and released while a shortcut is recorded. The next
// registration waits until this one's capture has let go of the recorder.
function ShortcutRegistration({
  shortcuts: configured,
  kinds,
  cancel,
  dictation: { onShortcut, stopCapture, onError },
}: {
  shortcuts: DictationShortcut[];
  kinds: DictationKind[];
  cancel: string[];
  dictation: Dictation;
}) {
  useMountEffect(() => {
    let disposed = false;
    let armed = false;
    let unlisten: (() => void) | undefined;

    lifecycle = lifecycle
      .then(async () => {
        if (disposed) return;
        unlisten = await events.shortcutEvent.listen(({ payload }) => {
          if (
            disposed ||
            !armed ||
            useDictationStatus.getState().capturingShortcut
          )
            return;
          const source =
            payload.type === "pressed" ? configured[payload.source] : null;
          onShortcut({
            type: payload.type,
            kind:
              (payload.type === "pressed" && kinds[payload.source]) ||
              "dictation",
            mode: source?.mode ?? "tap",
          });
        });
        if (disposed) {
          unlisten();
          return;
        }
        unwrap(await shortcuts.configure(configured, cancel));
        armed = !disposed;
        if (!disposed)
          useDictationStatus.setState({ ready: true, error: null });
      })
      .catch(onError);

    return () => {
      disposed = true;
      armed = false;
      unlisten?.();
      useDictationStatus.setState({ ready: false });
      const stopped = stopCapture();
      lifecycle = lifecycle
        .then(async () => {
          unlisten?.();
          await stopped;
          unwrap(await shortcuts.configure([], []));
        })
        .catch(() => {});
    };
  });
  return null;
}

/** What a printed dictation answers the CLI with. */
function printResult(job: {
  finalText: string;
  rawText: string;
  inserted: boolean;
  cancelled: boolean;
  error: string | null;
}): PrintResult {
  if (job.inserted)
    return { type: "printed", text: job.finalText, rawText: job.rawText };
  if (job.cancelled)
    return {
      type: "failed",
      code: "cancelled",
      message: "The dictation was cancelled.",
    };
  if (job.error !== null)
    return { type: "failed", code: "failed", message: job.error };
  return { type: "failed", code: "no_speech", message: "No speech was heard." };
}

/**
 * A few words beside the HUD on why a dictation failed. Never the error's own
 * text: a provider's message can be long, technical or hold what was said.
 */
function failureReason(failure: DictationFailure | null) {
  switch (failure?.step) {
    case "start":
      return t`Couldn't start recording`;
    case "transcribe":
      return t`Couldn't transcribe`;
    case "refine":
      if (failure.error instanceof VoiceEditFailed)
        return t`Couldn't edit the selection`;
      if (failure.error instanceof NothingToRewrite)
        return t`Nothing to rewrite`;
      return t`Couldn't process the text`;
    case "insert":
      return t`Couldn't type the text`;
    default:
      return null;
  }
}
