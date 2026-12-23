import { describe, expect, it } from "vitest";

import {
  updateLiveProgress,
  getCaptureWarning,
  type GeneralState,
  initialGeneralState,
  isBatchTranscriptionPending,
  markLiveCaptureStarted,
  markLiveFinalizing,
  markLiveStartRequested,
  releaseLiveCaptureGeneration,
} from "./general-shared";

describe("isBatchTranscriptionPending", () => {
  it.each([
    ["active", false, false, true],
    ["active", true, false, true],
    ["finalizing", false, false, true],
    ["finalizing", true, true, false],
    ["running_batch", null, null, true],
    ["active", true, true, false],
    ["inactive", false, false, false],
  ] as const)(
    "handles mode %s with requested=%s and active=%s",
    (sessionMode, requested, active, expected) => {
      expect(
        isBatchTranscriptionPending(sessionMode, {
          requestedLiveTranscription: requested,
          liveTranscriptionActive: active,
        }),
      ).toBe(expected);
    },
  );

  it("covers the post-stop gap before batch processing starts", () => {
    expect(
      isBatchTranscriptionPending(
        "inactive",
        {
          requestedLiveTranscription: null,
          liveTranscriptionActive: null,
        },
        true,
      ),
    ).toBe(true);
  });
});

function createLive(): GeneralState["live"] {
  return {
    ...initialGeneralState.live,
    captureHealth: { mic: null, speaker: null, unavailable: false },
    captureGenerationBySession: {},
    finalizingBySession: {},
    eventUnlistenersBySession: {},
  };
}

function createActiveLive(): GeneralState["live"] {
  return {
    ...createLive(),
    status: "active",
    sessionId: "session-1",
    requestedLiveTranscription: true,
    liveTranscriptionActive: true,
    amplitude: { mic: 0.4, speaker: 0.4 },
  };
}

describe("markLiveCaptureStarted", () => {
  it("keeps one generation per capture across lifecycle observations", () => {
    const live = createLive();

    markLiveStartRequested(live, "session-1");
    expect(live.captureGenerationBySession["session-1"]).toBe(1);
    markLiveCaptureStarted(live, "session-1");
    expect(live.captureGenerationBySession["session-1"]).toBe(1);
    markLiveCaptureStarted(live, "session-1");
    markLiveFinalizing(live, "session-1");
    expect(live.captureGenerationBySession["session-1"]).toBe(1);

    releaseLiveCaptureGeneration(live, "session-1");
    markLiveStartRequested(live, "session-1");
    expect(live.captureGenerationBySession["session-1"]).toBe(2);
  });

  it("keeps a finalizing session stable while another capture starts", () => {
    const live = createLive();

    markLiveStartRequested(live, "session-a");
    markLiveCaptureStarted(live, "session-a");
    markLiveFinalizing(live, "session-a");
    markLiveStartRequested(live, "session-b");

    expect(live.captureGenerationBySession).toEqual({
      "session-a": 1,
      "session-b": 2,
    });
  });
});

it("ends the connecting state when an attempt fails", () => {
  const live = createActiveLive();
  updateLiveProgress(live, { type: "connecting", session_id: "session-1" });
  expect(live.loadingPhase).toBe("connecting");
  updateLiveProgress(live, {
    type: "connection_error",
    session_id: "session-1",
    error: "unavailable",
  });
  expect(live.loadingPhase).toBe("idle");
  expect(live.lastError).toBe("unavailable");
});

it("keeps a failed channel warning through retries and healthy-channel frames", () => {
  const live = createActiveLive();
  const status = (error: string) =>
    updateLiveProgress(live, {
      type: "audio_error",
      session_id: "session-1",
      error,
      device: null,
      is_fatal: false,
    });
  status("audio_mic_unavailable: startup timeout");
  status("audio_speaker_ready");
  const warning = getCaptureWarning(live);
  expect(warning).not.toBeNull();
  updateLiveProgress(live, {
    type: "audio_initializing",
    session_id: "session-1",
  });
  updateLiveProgress(live, {
    type: "audio_ready",
    session_id: "session-1",
    device: null,
  });
  status("audio_capture_ready");
  expect(getCaptureWarning(live)).toBe(warning);
  status("audio_mic_ready");
  expect(getCaptureWarning(live)).toBeNull();
  status("audio_storage_backpressure");
  status("audio_capture_ready");
  expect(live.lastError).toBe("audio_storage_backpressure");
});
