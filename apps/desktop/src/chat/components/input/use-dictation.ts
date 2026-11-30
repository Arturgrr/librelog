import { useLingui } from "@lingui/react/macro";
import { Channel } from "@tauri-apps/api/core";
import { useCallback, useRef, useState } from "react";

import type { ChatEditorHandle, ChatEditorSelection } from "@anlg/editor/chat";
import {
  commands as dictationCommands,
  type RecordingUpdate,
} from "@anlg/plugin-dictation";
import { toast } from "@anlg/ui/components/ui/toast";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import {
  useDictationCleanupModel,
  useLanguageModel,
} from "~/ai/hooks/useLLMConnection";
import {
  refineTranscript,
  useCleanupPreferences,
  useSpokenRules,
  VoiceEditFailed,
} from "~/dictation/refine";
import { useConfigValue, useDictionaryEntries } from "~/shared/config";
import { useTabs } from "~/store/zustand/tabs";
import { useMicrophoneDevice } from "~/stt/microphone-priority";
import { useRunBatch } from "~/stt/useRunBatch";

type DictationPhase = "idle" | "starting" | "recording" | "transcribing";
const MAX_DICTATION_SECONDS = 5 * 60;
// Typing while a fit is computed moves the caret, so the text is fitted again to where it is.
const FIT_ATTEMPTS = 3;

/** Voice input into the chat composer, at the caret or over the selection it started on. */
export function useDictation({
  editorRef,
  disabled,
}: {
  editorRef: React.RefObject<ChatEditorHandle | null>;
  disabled?: boolean;
}) {
  const { t } = useLingui();
  const transcriptionSessionId = useRef(
    `chat-dictation-${crypto.randomUUID()}`,
  ).current;
  const runBatch = useRunBatch(transcriptionSessionId);
  const microphoneDevice = useMicrophoneDevice();
  const avoidBluetooth = useConfigValue("dictation_avoid_bluetooth_microphone");
  const cleanup = useConfigValue("dictation_cleanup");
  const voiceEdit = useConfigValue("dictation_voice_edit");
  const context = useConfigValue("dictation_context");
  const spoken = useSpokenRules();
  const replacements = useConfigValue(
    "personalization_dictionary_replacements",
  );
  const vocabulary = useDictionaryEntries();
  const model = useDictationCleanupModel();
  const editModel = useLanguageModel();
  const preferences = useCleanupPreferences();
  const [phase, setPhaseState] = useState<DictationPhase>("idle");
  const [elapsedSeconds, setElapsedSeconds] = useState(0);
  const phaseRef = useRef<DictationPhase>("idle");
  const startedAtRef = useRef(0);
  const elapsedTimerRef = useRef<ReturnType<typeof setInterval> | null>(null);
  const stopRef = useRef<() => Promise<void>>(async () => {});
  const mountedRef = useRef(true);
  const generationRef = useRef(0);
  const startInFlightRef = useRef(false);
  const cancellationRef = useRef<Promise<void> | null>(null);
  // Where the dictation started: a voice edit rewrites only this exact selection.
  const startedRef = useRef<ChatEditorSelection | null>(null);

  const setPhase = useCallback((nextPhase: DictationPhase) => {
    phaseRef.current = nextPhase;
    setPhaseState(nextPhase);
  }, []);

  const stopElapsedTimer = useCallback(() => {
    if (elapsedTimerRef.current) {
      clearInterval(elapsedTimerRef.current);
      elapsedTimerRef.current = null;
    }
  }, []);

  const cancelRecording = useCallback(() => {
    const cancellation = (cancellationRef.current ?? Promise.resolve()).then(
      () => cancelActiveRecording(transcriptionSessionId),
    );
    cancellationRef.current = cancellation;
    void cancellation.finally(() => {
      if (cancellationRef.current === cancellation) {
        cancellationRef.current = null;
      }
    });
    return cancellation;
  }, [transcriptionSessionId]);

  const start = useCallback(async () => {
    if (
      disabled ||
      !mountedRef.current ||
      startInFlightRef.current ||
      phaseRef.current !== "idle"
    ) {
      return;
    }

    setPhase("starting");
    startInFlightRef.current = true;
    const generation = generationRef.current;
    try {
      await cancellationRef.current;
      if (!mountedRef.current || generation !== generationRef.current) {
        return;
      }

      // A failing microphone ends the recording; what it captured is
      // transcribed as if stopped.
      let interrupted = false;
      const result = await dictationCommands.startRecording(
        microphoneDevice || null,
        transcriptionSessionId,
        avoidBluetooth ?? null,
        new Channel<RecordingUpdate>((update) => {
          if (update.type === "microphoneSilent") {
            toast.warning(
              t`Your microphone seems muted. Check its mute switch or input volume.`,
            );
            return;
          }
          if (update.type !== "interrupted") return;
          interrupted = true;
          if (generation === generationRef.current) void stopRef.current();
        }),
      );
      if (result.status === "error") {
        throw new Error(result.error);
      }
      if (!mountedRef.current || generation !== generationRef.current) {
        await cancelRecording();
        return;
      }

      startedAtRef.current = Date.now();
      startedRef.current = editorRef.current?.readSelection() ?? null;
      setElapsedSeconds(0);
      setPhase("recording");
      elapsedTimerRef.current = setInterval(() => {
        const elapsedSeconds = Math.floor(
          (Date.now() - startedAtRef.current) / 1_000,
        );
        setElapsedSeconds(Math.min(elapsedSeconds, MAX_DICTATION_SECONDS));
        if (elapsedSeconds >= MAX_DICTATION_SECONDS) {
          stopElapsedTimer();
          void stopRef.current();
        }
      }, 250);
      if (interrupted) void stopRef.current();
    } catch (error) {
      await cancelRecording();
      if (!mountedRef.current || generation !== generationRef.current) {
        return;
      }
      setPhase("idle");
      toast.error(t`Could not start voice input`, {
        description: t`Check microphone permission and the selected input device, then try again.`,
      });
      console.error("[chat-dictation] failed to start recording", error);
    } finally {
      startInFlightRef.current = false;
    }
  }, [
    avoidBluetooth,
    cancelRecording,
    disabled,
    editorRef,
    microphoneDevice,
    setPhase,
    stopElapsedTimer,
    t,
    transcriptionSessionId,
  ]);

  const stop = useCallback(async () => {
    if (phaseRef.current !== "recording") {
      return;
    }

    stopElapsedTimer();
    setPhase("transcribing");
    const generation = generationRef.current;
    let recordedPath: string | null = null;

    try {
      const result = await dictationCommands.stopRecording(
        transcriptionSessionId,
      );
      if (result.status === "error") {
        throw new Error(result.error);
      }
      recordedPath = result.data.filePath;
      if (result.data.interrupted) {
        toast.warning(
          t`The microphone stopped. Transcribing what was recorded.`,
        );
      }

      let transcript = "";
      await runBatch(recordedPath, {
        deferAudioFinalization: true,
        handlePersist: (words) => {
          transcript = words
            .slice()
            .sort((left, right) => left.start_ms - right.start_ms)
            .map((word) => word.text)
            .join("")
            .replace(/\s+/gu, " ")
            .trim();
        },
        keywords: [],
        notifyOnCompletion: false,
        numSpeakers: 1,
      });

      if (!transcript) {
        throw new Error("No speech was detected in the audio.");
      }
      const started = startedRef.current;
      const selection = voiceEdit ? (started?.selected ?? null) : null;
      const refined = await refineTranscript({
        operationId: transcriptionSessionId,
        text: transcript,
        terms: [],
        options: {
          cleanup,
          voiceEdit,
          context,
          replacements,
          vocabulary,
          spoken,
          ...preferences,
        },
        // The selection that was read checks the composer again before an
        // edit lands, so it needs no native fingerprint.
        field: selection
          ? { text: null, selection, fingerprint: "chat", context: null }
          : null,
        models: { cleanup: model, edit: editModel },
        signal: new AbortController().signal,
        // The composer's text reaches the model only with on-screen context allowed.
        before: context ? started?.before || null : null,
      });
      const live = () =>
        mountedRef.current && generation === generationRef.current;
      if (refined.edit) {
        if (live() && !started?.replace(refined.text)) {
          toast.warning(
            t`The selected text changed while you spoke, so it was left as it was.`,
          );
        }
      } else if (live()) {
        await typeAtCaret(editorRef, refined.text.trim(), live);
      }
      if (live() && refined.notice) toast.warning(refined.notice);
    } catch (error) {
      if (!mountedRef.current || generation !== generationRef.current) {
        return;
      }
      if (error instanceof VoiceEditFailed) {
        toast.warning(error.message);
        return;
      }
      const message = error instanceof Error ? error.message : String(error);
      if (/no speech|empty transcript/iu.test(message)) {
        toast.warning(t`No speech detected`, {
          description: t`Try speaking a little closer to the microphone.`,
        });
      } else {
        toast.error(t`Could not transcribe voice input`, {
          description: message,
        });
      }
      console.error("[chat-dictation] failed to transcribe recording", error);
    } finally {
      startedRef.current = null;
      if (recordedPath) {
        await discardTemporaryRecording(recordedPath);
      }
      setPhase("idle");
      if (mountedRef.current && generation === generationRef.current) {
        editorRef.current?.focus();
      }
    }
  }, [
    cleanup,
    context,
    editModel,
    editorRef,
    model,
    preferences,
    replacements,
    runBatch,
    setPhase,
    spoken,
    stopElapsedTimer,
    t,
    transcriptionSessionId,
    vocabulary,
    voiceEdit,
  ]);
  stopRef.current = stop;

  useMountEffect(() => {
    mountedRef.current = true;
    const unsubscribe = useTabs.subscribe((state, previous) => {
      if (state.chatMode === previous.chatMode) {
        return;
      }
      if (state.chatMode !== "FloatingClosed") {
        mountedRef.current = true;
        return;
      }

      mountedRef.current = false;
      generationRef.current += 1;
      stopElapsedTimer();
      if (phaseRef.current === "starting" || phaseRef.current === "recording") {
        void cancelRecording();
      }
      if (phaseRef.current !== "transcribing") {
        setPhase("idle");
      }
    });
    return () => {
      unsubscribe();
      mountedRef.current = false;
      generationRef.current += 1;
      stopElapsedTimer();
      if (phaseRef.current === "starting" || phaseRef.current === "recording") {
        void cancelRecording();
      }
    };
  });

  return {
    elapsedSeconds,
    phase,
    start,
    stop,
  };
}

/**
 * Types a plain dictation at the caret as it is now, fitted to the text before
 * it: capitalized only where a sentence starts, and joined over the period
 * before the caret when it finishes that sentence.
 */
async function typeAtCaret(
  editorRef: React.RefObject<ChatEditorHandle | null>,
  text: string,
  live: () => boolean,
) {
  for (let attempt = 0; attempt < FIT_ATTEMPTS; attempt++) {
    const read = editorRef.current?.readSelection();
    if (!read || !live()) break;
    let fit = { text, join: false };
    try {
      fit = await dictationCommands.fitDictationText(
        text,
        read.before,
        read.empty,
      );
    } catch {
      // Fitting is a nicety; the transcript itself is still typed.
    }
    if (!live()) return;
    if (
      read.replace(fit.text, { join: fit.join, separateFollowingWord: true })
    ) {
      editorRef.current?.focus();
      return;
    }
  }
  // The caret kept moving: the words still go in where it is now.
  if (live()) editorRef.current?.insertText(text);
}

async function cancelActiveRecording(transcriptionSessionId: string) {
  try {
    const result = await dictationCommands.cancelRecording(
      transcriptionSessionId,
    );
    if (result.status === "error") {
      throw new Error(result.error);
    }
  } catch (error) {
    console.error("[chat-dictation] failed to cancel recording", error);
  }
}

async function discardTemporaryRecording(filePath: string) {
  try {
    const result = await dictationCommands.discardRecording(filePath);
    if (result.status === "error") {
      throw new Error(result.error);
    }
  } catch (error) {
    console.error(
      "[chat-dictation] failed to discard temporary recording",
      error,
    );
  }
}
