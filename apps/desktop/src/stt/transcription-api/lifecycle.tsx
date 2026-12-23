import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useRef } from "react";

import {
  commands as localApi,
  events as localApiEvents,
  type TranscriptionApiConfig,
} from "@anlg/plugin-local-api";
import { toast } from "@anlg/ui/components/ui/toast";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { answerAppControl } from "./app-control";
import { answerDictationControl } from "./dictation-control";
import { apiModel, runTranscriptionApiJob } from "./job";
import { createMeetingStatusTracker } from "./meeting-status";

import { useDictationCleanupModel } from "~/ai/hooks/useLLMConnection";
import { AnnotationRequests } from "~/annotate/lifecycle";
import { rankStoredDictationKeywords } from "~/dictation/learning";
import {
  refineOutcome,
  useCleanupPreferences,
  useSpokenRules,
} from "~/dictation/refine";
import { useDictationStatus } from "~/dictation/state";
import type { DictationPrint } from "~/dictation/state";
import {
  reloadSettingsWrittenElsewhere,
  useSettingsReady,
} from "~/settings/queries";
import { useConfigValue, useDictionaryEntries } from "~/shared/config";
import { listenerStore } from "~/store/zustand/listener/instance";
import { useRunBatch } from "~/stt/useRunBatch";
import { useSTTConnection } from "~/stt/useSTTConnection";

export const TRANSCRIPTION_API_STATUS_QUERY_KEY = [
  "transcription-api-status",
] as const;

export function parseAllowedOrigins(value: string) {
  return value
    .split(/[\s,]+/u)
    .map((origin) => origin.trim())
    .filter(Boolean);
}

// Starts, restarts and stops the server one change at a time, in order.
let serverChange: Promise<unknown> = Promise.resolve();

function changeServer(config: TranscriptionApiConfig | null) {
  const change = serverChange.then(async () => {
    const result = config
      ? await localApi.startTranscriptionApi(config)
      : await localApi.stopTranscriptionApi();
    if (result.status === "error") toast.error(result.error);
  });
  serverChange = change.catch(console.error);
  return serverChange;
}

/**
 * Runs the local transcription API while it is turned on in Settings: the
 * server in the native side, and the jobs it hands over, transcribed with the
 * selected on-device model.
 */
export function TranscriptionApiLifecycle() {
  const settingsReady = useSettingsReady();
  const enabled = useConfigValue("local_transcription_api_enabled");
  if (!settingsReady || !enabled) return null;
  return <TranscriptionApiServer />;
}

function TranscriptionApiServer() {
  const queryClient = useQueryClient();
  const port = useConfigValue("local_transcription_api_port");
  const maxUploadMb = useConfigValue("local_transcription_api_max_upload_mb");
  const origins = useConfigValue("local_transcription_api_allowed_origins");

  useEffect(() => {
    void changeServer({
      port,
      maxUploadMb,
      allowedOrigins: parseAllowedOrigins(origins || ""),
    }).then(() =>
      queryClient.invalidateQueries({
        queryKey: TRANSCRIPTION_API_STATUS_QUERY_KEY,
      }),
    );
  }, [port, maxUploadMb, origins, queryClient]);

  useMountEffect(() => () => {
    void changeServer(null).then(() =>
      queryClient.invalidateQueries({
        queryKey: TRANSCRIPTION_API_STATUS_QUERY_KEY,
      }),
    );
  });

  return (
    <>
      <TranscriptionApiJobs />
      <AppControl />
      <DictationControl />
      <MeetingStatusReport />
      <AnnotationRequests />
    </>
  );
}

/** Carries out what agents, scripts and device keys ask the app to do. */
function AppControl() {
  useMountEffect(() => {
    const requests = localApiEvents.appControlRequest.listen(({ payload }) => {
      void answerAppControl(payload)
        .catch((error) => {
          console.error("[local-api] control", error);
          return {
            type: "failed",
            code: "failed",
            message: "Librelog could not do that.",
          } as const;
        })
        .then((outcome) => localApi.completeAppControl(payload.id, outcome))
        .catch(console.error);
    });
    return () => void requests.then((unlisten) => unlisten());
  });
  return null;
}

/**
 * Answers the CLI's dictation commands and its notices of settings it
 * changed in the database.
 */
function DictationControl() {
  const enabled = useConfigValue("dictation_enabled");
  const current = useRef(enabled);
  current.current = enabled;

  useMountEffect(() => {
    const prints = new Map<string, DictationPrint>();
    const requests = localApiEvents.dictationControlRequest.listen(
      ({ payload }) => {
        void answerDictationControl(payload, {
          enabled: current.current,
          status: useDictationStatus.getState,
          prints,
        })
          .then((outcome) =>
            localApi.completeDictationControl(payload.id, outcome),
          )
          .catch(console.error);
      },
    );
    const abandoned = localApiEvents.dictationControlAbandoned.listen(
      ({ payload }) => {
        const print = prints.get(payload.id);
        if (!print) return;
        prints.delete(payload.id);
        useDictationStatus.getState().control?.abandon(print);
      },
    );
    const settings = localApiEvents.transcriptionApiSettingsChanged.listen(
      ({ payload }) => {
        void reloadSettingsWrittenElsewhere(payload.keys).catch(console.error);
      },
    );
    return () => {
      void requests.then((unlisten) => unlisten());
      void abandoned.then((unlisten) => unlisten());
      void settings.then((unlisten) => unlisten());
    };
  });

  return null;
}

// Levels change many times a second while recording; callers following the
// meeting need a few updates a second, not every audio frame.
const MEETING_STATUS_INTERVAL_MS = 250;

/** Keeps the meeting status `GET /v1/meeting/status` answers up to date. */
function MeetingStatusReport() {
  useMountEffect(() => {
    const track = createMeetingStatusTracker();
    let sent = "";
    let sentAt = 0;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const send = async () => {
      timer = undefined;
      const status = track(listenerStore.getState());
      const key = JSON.stringify(status);
      if (key === sent) return;
      sent = key;
      sentAt = Date.now();
      await localApi.setMeetingStatus(status);
    };
    const report = () => void send().catch(console.error);
    const unsubscribe = listenerStore.subscribe(() => {
      if (timer) return;
      const wait = MEETING_STATUS_INTERVAL_MS - (Date.now() - sentAt);
      timer = setTimeout(report, Math.max(0, wait));
    });
    report();
    return () => {
      unsubscribe();
      clearTimeout(timer);
    };
  });

  return null;
}

function TranscriptionApiJobs() {
  const id = useRef(`transcription-api-${crypto.randomUUID()}`).current;
  const runBatch = useRunBatch(id);
  const { conn } = useSTTConnection();
  const provider = useConfigValue("current_stt_provider");
  const model = useConfigValue("current_stt_model");
  const cleanupModel = useDictationCleanupModel();
  const preferences = useCleanupPreferences();
  const spoken = useSpokenRules();
  const replacements = useConfigValue(
    "personalization_dictionary_replacements",
  );
  const vocabulary = useDictionaryEntries();
  const current = useRef({
    runBatch,
    conn,
    provider,
    model,
    cleanupModel,
    preferences,
    spoken,
    replacements,
    vocabulary,
  });
  current.current = {
    runBatch,
    conn,
    provider,
    model,
    cleanupModel,
    preferences,
    spoken,
    replacements,
    vocabulary,
  };

  const ready = conn !== null;
  useEffect(() => {
    void localApi.setTranscriptionApiModel(apiModel(provider, model, ready));
  }, [provider, model, ready]);

  useMountEffect(() => {
    const running = new Map<string, AbortController>();
    const jobs = localApiEvents.transcriptionApiJob.listen(({ payload }) => {
      const controller = new AbortController();
      running.set(payload.id, controller);
      void runTranscriptionApiJob(payload, {
        signal: controller.signal,
        connection: () => current.current,
        dictating: () => {
          const { phase, pending } = useDictationStatus.getState();
          return phase !== "idle" || pending > 0;
        },
        transcribe: async (filePath, { languages, signal, ...target }) => {
          let words: {
            text: string;
            start_ms: number;
            end_ms: number;
          }[] = [];
          const used = await current.current.runBatch(filePath, {
            ...target,
            signal,
            languages,
            deferAudioFinalization: true,
            notifyOnCompletion: false,
            numSpeakers: 1,
            keywords: await rankStoredDictationKeywords("speech"),
            handlePersist: (persisted) => {
              words = persisted.slice().sort((a, b) => a.start_ms - b.start_ms);
            },
          });
          return {
            words: words.map((word) => ({
              text: word.text,
              startMs: word.start_ms,
              endMs: word.end_ms,
            })),
            model: used.model,
            languages: used.languages,
          };
        },
        refine: async (text, cleanup, signal) => {
          const {
            cleanupModel,
            preferences,
            spoken,
            replacements,
            vocabulary,
          } = current.current;
          return refineOutcome({
            operationId: crypto.randomUUID(),
            text,
            terms: await rankStoredDictationKeywords("text"),
            options: {
              cleanup,
              voiceEdit: false,
              context: false,
              replacements: replacements || [],
              vocabulary,
              spoken,
              ...preferences,
              voicePrompt: false,
            },
            field: null,
            models: { cleanup: cleanup ? cleanupModel : null, edit: null },
            signal,
          });
        },
      })
        .then((outcome) =>
          localApi.completeTranscriptionApiJob(payload.id, outcome),
        )
        .catch(console.error)
        .finally(() => running.delete(payload.id));
    });
    const cancels = localApiEvents.transcriptionApiJobCancelled.listen(
      ({ payload }) => running.get(payload.id)?.abort(),
    );
    return () => {
      for (const controller of running.values()) controller.abort();
      void jobs.then((unlisten) => unlisten());
      void cancels.then((unlisten) => unlisten());
      void localApi.setTranscriptionApiModel(null);
    };
  });

  return null;
}
