import { describe, expect, it } from "vitest";

import {
  createMeetingStatusTracker,
  type MeetingStatusSource,
} from "./meeting-status";

const NOW = Date.parse("2026-12-21T10:00:30.000Z");

function source(
  live: Partial<MeetingStatusSource["live"]> = {},
  batch: MeetingStatusSource["batch"] = {},
): MeetingStatusSource {
  return {
    live: {
      status: "inactive",
      loading: false,
      sessionId: null,
      seconds: 0,
      paused: false,
      muted: false,
      amplitude: { mic: 0, speaker: 0 },
      batchTranscriptionPendingBySession: {},
      ...live,
    },
    batch,
  };
}

describe("createMeetingStatusTracker", () => {
  it("reports a recording with its start, rounded levels, and nothing when idle", () => {
    const track = createMeetingStatusTracker(() => NOW);

    expect(track(source())).toMatchObject({
      phase: "inactive",
      sessionId: null,
      startedAt: null,
      finalTranscription: null,
    });
    expect(track(source({ loading: true, sessionId: "s1" })).phase).toBe(
      "starting",
    );

    const recording = track(
      source({
        status: "active",
        sessionId: "s1",
        seconds: 30,
        amplitude: { mic: 0.4567, speaker: 0.1 },
      }),
    );
    expect(recording).toMatchObject({
      phase: "recording",
      sessionId: "s1",
      startedAt: "2026-12-21T10:00:00.000Z",
      seconds: 30,
      levels: { mic: 0.46, speaker: 0.1 },
    });

    const paused = track(
      source({
        status: "active",
        sessionId: "s1",
        seconds: 31,
        paused: true,
        amplitude: { mic: 0.5, speaker: 0.5 },
      }),
    );
    expect(paused.startedAt).toBe("2026-12-21T10:00:00.000Z");
    expect(paused.levels).toEqual({ mic: 0, speaker: 0 });
  });

  it("follows the last meeting's final transcription until it is saved", () => {
    const track = createMeetingStatusTracker(() => NOW);
    track(source({ status: "active", sessionId: "s1" }));

    expect(
      track(
        source({
          status: "finalizing",
          sessionId: "s1",
          batchTranscriptionPendingBySession: { s1: true },
        }),
      ).finalTranscription,
    ).toMatchObject({ sessionId: "s1", state: "pending", progress: 0 });

    expect(
      track(source({}, { s1: { percentage: 0.4, phase: "transcribing" } })),
    ).toMatchObject({
      phase: "inactive",
      sessionId: null,
      finalTranscription: {
        sessionId: "s1",
        state: "running",
        progress: 0.4,
        step: "transcribing",
      },
    });

    // The listener clears the batch once the transcript is saved.
    expect(track(source()).finalTranscription).toMatchObject({
      state: "done",
      progress: 1,
    });
  });

  it("reports a failed final transcription with its error", () => {
    const track = createMeetingStatusTracker(() => NOW);
    track(source({ status: "active", sessionId: "s1" }));

    expect(
      track(source({}, { s1: { percentage: 0.2, error: "Model missing" } }))
        .finalTranscription,
    ).toMatchObject({ state: "failed", error: "Model missing" });
    expect(track(source()).finalTranscription).toBeNull();
  });
});
