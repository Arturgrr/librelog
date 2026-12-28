import { create as mutate } from "mutative";
import type { StoreApi } from "zustand";

import type {
  BatchTranscriptWord,
  LiveTranscriptDelta,
  LiveTranscriptSegment,
  LiveTranscriptSegmentDelta,
} from "@anlg/plugin-transcription";

// The database retains the complete transcript; UI/native previews only need recent context.
export const LIVE_TRANSCRIPT_PREVIEW_SEGMENT_LIMIT = 200;

export type BatchPersistCallback = (
  words: BatchTranscriptWord[],
  /** The language most of them were heard in, when the model says. */
  language: string | null,
) => void;

export type LiveTranscriptPersistCallback = (
  delta: LiveTranscriptDelta,
) => void;

export type OnStoppedCallback = (
  sessionId: string,
  details: {
    durationSeconds: number;
    stoppedAtMs?: number;
    chunkedAudio?: boolean;
    audioDeletionFailed?: boolean;
    audioPath: string | null;
    requestedLiveTranscription: boolean;
    liveTranscriptionActive: boolean;
    needsBatchRepair: boolean;
  },
) => void | Promise<void>;

export type TranscriptState = {
  liveSegments: LiveTranscriptSegment[];
  handlePersistBySession: Record<string, LiveTranscriptPersistCallback>;
  onStoppedBySession: Record<string, OnStoppedCallback>;
};

export type TranscriptActions = {
  setTranscriptPersist: (
    sessionId: string,
    callback?: LiveTranscriptPersistCallback,
  ) => void;
  setOnStopped: (sessionId: string, callback?: OnStoppedCallback) => void;
  handleTranscriptDelta: (
    sessionId: string,
    delta: LiveTranscriptDelta,
  ) => void;
  handleTranscriptSegmentDelta: (delta: LiveTranscriptSegmentDelta) => void;
  takeOnStopped: (sessionId: string) => OnStoppedCallback | undefined;
  resetTranscript: () => void;
};

const initialState: TranscriptState = {
  liveSegments: [],
  handlePersistBySession: {},
  onStoppedBySession: {},
};

export const createTranscriptSlice = <
  T extends TranscriptState & TranscriptActions,
>(
  set: StoreApi<T>["setState"],
  get: StoreApi<T>["getState"],
): TranscriptState & TranscriptActions => ({
  ...initialState,
  setTranscriptPersist: (sessionId, callback) => {
    set((state) =>
      mutate(state, (draft) => {
        if (callback) {
          draft.handlePersistBySession[sessionId] = callback;
        } else {
          delete draft.handlePersistBySession[sessionId];
        }
      }),
    );
  },
  setOnStopped: (sessionId, callback) => {
    set((state) =>
      mutate(state, (draft) => {
        if (callback) {
          draft.onStoppedBySession[sessionId] = callback;
        } else {
          delete draft.onStoppedBySession[sessionId];
        }
      }),
    );
  },
  handleTranscriptDelta: (sessionId, delta) => {
    if (delta.new_words.length === 0 && delta.replaced_ids.length === 0) {
      return;
    }

    get().handlePersistBySession[sessionId]?.(delta);
  },
  handleTranscriptSegmentDelta: (delta) => {
    if (delta.upserts.length === 0 && delta.removed_ids.length === 0) {
      return;
    }
    set((state) =>
      mutate(state, (draft) => {
        draft.liveSegments = applyLiveSegmentDelta(draft.liveSegments, delta);
      }),
    );
  },
  takeOnStopped: (sessionId) => {
    const callback = get().onStoppedBySession[sessionId];
    set((state) =>
      mutate(state, (draft) => {
        delete draft.onStoppedBySession[sessionId];
        delete draft.handlePersistBySession[sessionId];
      }),
    );
    return callback;
  },
  resetTranscript: () => {
    set((state) =>
      mutate(state, (draft) => {
        draft.liveSegments = [];
      }),
    );
  },
});

function applyLiveSegmentDelta(
  segments: LiveTranscriptSegment[],
  delta: LiveTranscriptSegmentDelta,
): LiveTranscriptSegment[] {
  const changedIds = new Set([
    ...delta.removed_ids,
    ...delta.upserts.map((segment) => segment.id),
  ]);
  const nextSegments = segments.filter(
    (segment) => !changedIds.has(segment.id),
  );
  nextSegments.push(...delta.upserts);
  nextSegments.sort(
    (a, b) =>
      a.start_ms - b.start_ms ||
      a.end_ms - b.end_ms ||
      a.id.localeCompare(b.id),
  );
  return nextSegments.slice(-LIVE_TRANSCRIPT_PREVIEW_SEGMENT_LIMIT);
}
