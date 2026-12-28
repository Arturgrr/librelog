import { t } from "@lingui/core/macro";
import type { StoreApi } from "zustand";

import {
  type BatchErrorCode,
  type TranscriptionEvent,
  type TranscriptionParams,
  type TranscriptionResult,
  type TranscriptionSession,
  commands as transcriptionCommands,
  events as transcriptionEvents,
} from "@anlg/plugin-transcription";
import { toast } from "@anlg/ui/components/ui/toast";

import {
  EMPTY_BATCH_TRANSCRIPT_ERROR,
  type BatchActions,
  type BatchPhase,
  type BatchState,
} from "./batch";

import { playCompletionSound } from "~/shared/completion-sound";
import { BatchResponseProcessingError } from "~/stt/batch-response-processing-error";

type BatchStore = BatchActions & BatchState;

export async function notifyBatchCompleted() {
  void playCompletionSound();
}

export const runBatchSession = async <T extends BatchStore>(
  get: StoreApi<T>["getState"],
  sessionId: string,
  params: TranscriptionParams,
  options?: {
    notifyOnCompletion?: boolean;
    signal?: AbortSignal;
    recovery?: boolean;
    phase?: BatchPhase;
  },
) => {
  const resume = get().batch[sessionId]?.recovered === true;
  get().handleBatchStarted(sessionId, options?.phase);

  let unlisten: (() => void) | undefined;
  let settled = false;

  const cleanup = (clearSession = true) => {
    if (unlisten) {
      unlisten();
      unlisten = undefined;
    }

    get().clearBatchPersist(sessionId);

    if (clearSession) {
      get().clearBatchSession(sessionId);
    }
  };

  const resolveSuccess = (
    result: TranscriptionResult,
    resolve: () => void,
    reject: (reason?: unknown) => void,
  ) => {
    if (settled) {
      return;
    }

    settled = true;

    try {
      if (!get().handleBatchResult(sessionId, result)) {
        throw new Error(EMPTY_BATCH_TRANSCRIPT_ERROR);
      }
      warnSpeakerSeparationFailed(sessionId, result);
      cleanup();
    } catch (error) {
      console.error("[runBatch] error handling batch response", error);
      const errorMessage =
        error instanceof Error ? error.message : String(error);
      get().handleBatchFailed(sessionId, errorMessage);
      cleanup(false);
      reject(
        error instanceof Error && error.message === EMPTY_BATCH_TRANSCRIPT_ERROR
          ? error
          : new BatchResponseProcessingError(error),
      );
      return;
    }

    resolve();
  };

  const rejectFailure = (
    error: unknown,
    reject: (reason?: unknown) => void,
    options?: {
      clearSession?: boolean;
      terminalReason?: "failed" | "timed_out";
      errorCode?: BatchErrorCode;
    },
  ) => {
    if (settled) {
      return;
    }

    settled = true;

    const errorMessage = error instanceof Error ? error.message : String(error);
    get().handleBatchFailed(
      sessionId,
      errorMessage,
      options?.terminalReason,
      options?.errorCode,
    );
    cleanup(options?.clearSession ?? false);
    reject(error);
  };

  const rejectStopped = (reject: (reason?: unknown) => void) => {
    if (settled) {
      return;
    }

    settled = true;
    get().handleBatchStopped(sessionId);
    cleanup(false);
    reject(new Error("Transcription stopped."));
  };

  await new Promise<void>((resolve, reject) => {
    transcriptionEvents.transcriptionEvent
      .listen(({ payload }) => {
        if (settled || payload.session_id !== sessionId) {
          return;
        }

        if (payload.type === "started") {
          return;
        }

        if (payload.type === "progress") {
          get().handleBatchProgress(sessionId, payload.percentage);
          return;
        }

        if (payload.type === "completed") {
          resolveSuccess(payload.result, resolve, reject);
          return;
        }

        if (payload.type === "stopped") {
          rejectStopped(reject);
          return;
        }

        if (payload.type === "failed") {
          rejectFailure(payload.error, reject, {
            terminalReason:
              payload.code === "timed_out" ? "timed_out" : "failed",
            errorCode: payload.code,
          });
        }
      })
      .then((fn) => {
        unlisten = fn;
        if (options?.signal?.aborted) {
          rejectStopped(reject);
          return;
        }

        transcriptionCommands
          .startTranscription(params, resume)
          .then(async (result) => {
            if (options?.signal?.aborted) {
              try {
                if (result.status === "ok")
                  await transcriptionCommands.stopTranscription(sessionId);
              } finally {
                rejectStopped(reject);
              }
              return;
            }
            if (settled) {
              return;
            }
            if (result.status === "error") {
              console.error(result.error);
              rejectFailure(result.error, reject);
              return;
            }
            if (result.data.type === "completed") {
              resolveSuccess(result.data.result, resolve, reject);
            }
          })
          .catch((error) => {
            console.error(error);
            rejectFailure(error, reject);
          });
      })
      .catch((error) => {
        console.error(error);
        rejectFailure(error, reject);
      });
  });

  if (options?.notifyOnCompletion !== false) {
    await notifyBatchCompleted();
  }
};

export async function hasConflictingBatchSession(params: TranscriptionParams) {
  try {
    const result = await transcriptionCommands.transcriptionConflicts(params);
    if (result.status === "ok") {
      return result.data;
    }
    console.error("[runBatch] failed to list batch sessions", result.error);
  } catch (error) {
    console.error("[runBatch] failed to list batch sessions", error);
  }
  return false;
}

export async function acknowledgeCompletedBatch(sessionId: string) {
  try {
    const result =
      await transcriptionCommands.acknowledgeCompletedTranscription(sessionId);
    if (result.status === "error") {
      console.error("[runBatch] failed to acknowledge batch", result.error);
    }
  } catch (error) {
    console.error("[runBatch] failed to acknowledge batch", error);
  }
}

export async function recoverRunningBatchSessions<T extends BatchStore>(
  get: StoreApi<T>["getState"],
  onResumable?: (sessions: TranscriptionSession[]) => void,
) {
  const pending = new Set<string>();
  const resumable = new Set<string>();
  const finished = new Map<string, TranscriptionEvent["type"]>();
  let unlisten: (() => void) | undefined;
  const release = (sessionId: string) => {
    pending.delete(sessionId);
    if (pending.size === 0) {
      unlisten?.();
      unlisten = undefined;
    }
  };

  unlisten = await transcriptionEvents.transcriptionEvent.listen(
    ({ payload }) => {
      const sessionId = payload.session_id;
      if (!pending.has(sessionId)) {
        if (payload.type !== "started" && payload.type !== "progress") {
          finished.set(sessionId, payload.type);
        }
        return;
      }
      if (get().batch[sessionId]?.recovered !== true) {
        release(sessionId);
        return;
      }

      switch (payload.type) {
        case "started":
          return;
        case "progress":
          get().handleBatchProgress(sessionId, payload.percentage);
          return;
        case "completed":
          if (resumable.has(sessionId)) {
            get().handleBatchCompleted(sessionId);
          } else {
            console.warn(
              "[runBatch] recovered batch finished without a persist target",
              { sessionId },
            );
            get().clearBatchSession(sessionId);
          }
          break;
        case "stopped":
          get().handleBatchStopped(sessionId);
          break;
        case "failed":
          get().handleBatchFailed(
            sessionId,
            payload.error,
            payload.code === "timed_out" ? "timed_out" : "failed",
            payload.code,
          );
          break;
      }
      release(sessionId);
    },
  );

  try {
    const result = await transcriptionCommands.listTranscriptionSessions();
    if (result.status === "error") {
      throw new Error(result.error);
    }
    const recovered: TranscriptionSession[] = [];
    for (const session of result.data) {
      if (get().batch[session.session_id]) {
        continue;
      }
      const finishedAs = finished.get(session.session_id);
      const completed = session.completed || finishedAs === "completed";
      if (
        (finishedAs !== undefined && finishedAs !== "completed") ||
        (completed && !session.resume_context)
      ) {
        continue;
      }
      get().handleBatchRecovered(session.session_id);
      if (session.resume_context) {
        resumable.add(session.session_id);
        recovered.push(session);
      }
      if (completed) {
        get().handleBatchCompleted(session.session_id);
      } else {
        pending.add(session.session_id);
      }
    }
    if (recovered.length > 0) {
      onResumable?.(recovered);
    }
  } finally {
    finished.clear();
    if (pending.size === 0) {
      unlisten?.();
      unlisten = undefined;
    }
  }

  return () => {
    pending.clear();
    unlisten?.();
    unlisten = undefined;
  };
}

/** The transcript arrived, but the step that tells speakers apart failed. */
function warnSpeakerSeparationFailed(
  sessionId: string,
  { speaker_separation_error: error }: TranscriptionResult,
) {
  if (!error) return;
  toast.warning(t`Speaker separation failed`, {
    id: `speaker-separation-${sessionId}`,
    description: t`The transcript was saved, but everyone on each side is one speaker. ${error}`,
  });
}
