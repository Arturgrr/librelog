import { beforeEach, describe, expect, test, vi } from "vitest";
import { createStore } from "zustand";

import type {
  LiveTranscriptDelta,
  LiveTranscriptSegment,
} from "@anlg/plugin-transcription";

import {
  createTranscriptSlice,
  LIVE_TRANSCRIPT_PREVIEW_SEGMENT_LIMIT,
  type TranscriptActions,
  type TranscriptState,
} from "./transcript";

const createTranscriptStore = () => {
  return createStore<TranscriptState & TranscriptActions>((set, get) =>
    createTranscriptSlice(set, get),
  );
};

describe("transcript slice", () => {
  type TranscriptStore = ReturnType<typeof createTranscriptStore>;
  let store: TranscriptStore;

  beforeEach(() => {
    store = createTranscriptStore();
  });

  test("forwards persisted transcript deltas to the callback", () => {
    const persist = vi.fn();
    store.getState().setTranscriptPersist("session-1", persist);

    const delta: LiveTranscriptDelta = {
      new_words: [
        {
          id: "word-1",
          text: " hello",
          start_ms: 0,
          end_ms: 100,
          channel: 0,
          state: "final",
          speaker_index: 0,
        },
      ],
      replaced_ids: ["old-word"],
      partials: [],
    };

    store.getState().handleTranscriptDelta("session-1", delta);

    expect(persist).toHaveBeenCalledTimes(1);
    expect(persist).toHaveBeenCalledWith(delta);

    store.getState().handleTranscriptDelta("session-1", {
      new_words: [],
      replaced_ids: [],
      partials: [{ text: " hel", start_ms: 200, end_ms: 300, channel: 0 }],
    });
    expect(persist).toHaveBeenCalledTimes(1);
  });

  test("applies segment deltas without retaining a second segment index", () => {
    const segment = (id: string, startMs: number): LiveTranscriptSegment => ({
      id,
      key: {
        channel: "DirectMic",
        speaker_index: null,
        speaker_human_id: null,
      },
      start_ms: startMs,
      end_ms: startMs + 100,
      text: id,
      words: [],
    });

    store.getState().handleTranscriptSegmentDelta({
      upserts: [segment("later", 200), segment("earlier", 100)],
      removed_ids: [],
    });
    store.getState().handleTranscriptSegmentDelta({
      upserts: [segment("later", 150)],
      removed_ids: ["earlier"],
    });

    expect(store.getState().liveSegments).toEqual([segment("later", 150)]);
  });

  test("does not publish an empty segment delta", () => {
    const subscriber = vi.fn();
    const unsubscribe = store.subscribe(subscriber);

    store.getState().handleTranscriptSegmentDelta({
      upserts: [],
      removed_ids: [],
    });

    expect(subscriber).not.toHaveBeenCalled();
    unsubscribe();
  });

  test("bounds the retained segment preview independently of persistence", () => {
    const segmentCount = LIVE_TRANSCRIPT_PREVIEW_SEGMENT_LIMIT + 5;
    const segments: LiveTranscriptSegment[] = Array.from(
      { length: segmentCount },
      (_, index) => ({
        id: `segment-${index}`,
        key: {
          channel: "DirectMic",
          speaker_index: null,
          speaker_human_id: null,
        },
        start_ms: index * 100,
        end_ms: index * 100 + 50,
        text: `segment ${index}`,
        words: [],
      }),
    );

    store.getState().handleTranscriptSegmentDelta({
      upserts: segments,
      removed_ids: [],
    });

    expect(store.getState().liveSegments).toHaveLength(
      LIVE_TRANSCRIPT_PREVIEW_SEGMENT_LIMIT,
    );
    expect(store.getState().liveSegments[0]?.id).toBe("segment-5");
  });

  test("resetTranscript clears the preview and keeps the callbacks", () => {
    store.getState().setTranscriptPersist("session-1", vi.fn());
    store.getState().setOnStopped("session-1", vi.fn());

    store.getState().resetTranscript();

    expect(store.getState().liveSegments).toEqual([]);
    expect(store.getState().handlePersistBySession).toEqual({
      "session-1": expect.any(Function),
    });
    expect(store.getState().onStoppedBySession).toEqual({
      "session-1": expect.any(Function),
    });
  });
});
