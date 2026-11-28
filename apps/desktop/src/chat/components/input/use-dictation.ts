import { useLingui } from "@lingui/react/macro";
import { Channel } from "@tauri-apps/api/core";
import { useCallback, useRef, useState } from "react";

import type { ChatEditorHandle } from "@anlg/editor/chat";
import {
  commands as dictationCommands,
  type RecordingUpdate,
} from "@anlg/plugin-dictation";
import { toast } from "@anlg/ui/components/ui/toast";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { useDictationCleanupModel } from "~/ai/hooks/useLLMConnection";
import {
  refineTranscript,
  useCleanupPreferences,
  useSpokenRules,
} from "~/dictation/refine";
import { useConfigValue, useDictionaryEntries } from "~/shared/config";
import { useTabs } from "~/store/zustand/tabs";
import { useRunBatch } from "~/stt/useRunBatch";

type DictationPhase = "idle" | "starting" | "recording" | "transcribing";
const MAX_DICTATION_SECONDS = 5 * 60;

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
  const microphoneDevice = useConfigValue("microphone_device");
  const avoidBluetooth = useConfigValue("dictation_avoid_bluetooth_microphone");
  const cleanup = useConfigValue("dictation_cleanup");
  const spoken = useSpokenRules();
  const replacements = useConfigValue(
    "personalization_dictionary_replacements",
  );
  const vocabulary = useDictionaryEntries();
  const model = useDictationCleanupModel();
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
      // The composer has no selection to edit by voice: spoken commands,
      // cleanup and saved replacements only.
      const refined = await refineTranscript({
        operationId: transcriptionSessionId,
        text: transcript,
        terms: [],
        options: {
          cleanup,
          voiceEdit: false,
          context: false,
          replacements,
          vocabulary,
          spoken,
          ...preferences,
        },
        field: null,
        // Nothing is edited by voice here, so only cleanup's model is used.
        models: { cleanup: model, edit: null },
        signal: new AbortController().signal,
      });
      if (mountedRef.current && generation === generationRef.current) {
        editorRef.current?.insertText(refined.text);
        if (refined.notice) toast.warning(refined.notice);
      }
    } catch (error) {
      if (!mountedRef.current || generation !== generationRef.current) {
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
