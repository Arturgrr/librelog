import { beforeEach, describe, expect, it, vi } from "vitest";

const { capture, fsSync, execute, catalog, settings } = vi.hoisted(() => ({
  capture: {
    startRecording: vi.fn(),
    stopRecording: vi.fn(),
    deleteCapture: vi.fn(async () => ({ status: "ok", data: null })),
  },
  fsSync: { attachmentImport: vi.fn() },
  execute: vi.fn(async () => undefined),
  catalog: vi.fn(async () => undefined),
  settings: { meeting_screen_video: false },
}));

vi.mock("@anlg/plugin-capture", () => ({ commands: capture }));
vi.mock("@anlg/plugin-fs-sync", () => ({ commands: fsSync }));
vi.mock("@anlg/ui/components/ui/toast", () => ({
  toast: { warning: vi.fn(), error: vi.fn() },
}));
vi.mock("~/db", () => ({ executeTransaction: execute }));
vi.mock("~/db/write-queue", () => ({
  enqueueDatabaseWrite: (_key: string, write: () => unknown) => write(),
}));
vi.mock("~/session/attachments", () => ({
  catalogLocalNoteAttachment: catalog,
}));
vi.mock("~/settings/queries", () => ({
  getStoredSettingValues: async () => ({ values: settings }),
}));
vi.mock("~/shared/config", () => ({
  resolveConfigValue: (
    key: keyof typeof settings,
    stored: { values: typeof settings },
  ) => stored.values[key],
}));

import {
  parseMeetingScreenVideo,
  startMeetingScreenVideo,
  videoTimeFor,
} from "./meeting-screen-video";

describe("the meeting's screen video", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    settings.meeting_screen_video = false;
  });

  it("records nothing while the setting is off", async () => {
    const stop = await startMeetingScreenVideo({ sessionId: "s1" });
    await stop();
    expect(capture.startRecording).not.toHaveBeenCalled();
  });

  it("records the whole screen for longer than a capture and attaches the movie", async () => {
    settings.meeting_screen_video = true;
    capture.startRecording.mockResolvedValue({
      status: "ok",
      data: { status: "recording", output: "mp4" },
    });
    capture.stopRecording.mockResolvedValue({
      status: "ok",
      data: {
        status: "captured",
        entry: {
          id: "cap-1",
          path: "/tmp/cap.mp4",
          durationMs: 60_000,
          width: 1920,
          height: 1080,
        },
      },
    });
    fsSync.attachmentImport.mockResolvedValue({
      status: "ok",
      data: {
        path: "/notes/s1/attachments/screen.mp4",
        attachmentId: "screen.mp4",
        sizeBytes: 42,
        sha256: "a".repeat(64),
      },
    });

    const stop = await startMeetingScreenVideo({ sessionId: "s1" });
    expect(capture.startRecording.mock.calls[0][0]).toMatchObject({
      mode: "fullscreen",
      microphone: false,
      systemAudio: false,
      showCard: false,
      maxDurationS: 6 * 60 * 60,
    });
    await stop();

    expect(fsSync.attachmentImport).toHaveBeenCalledWith(
      "s1",
      "/tmp/cap.mp4",
      expect.stringMatching(/^screen-.*\.mp4$/),
    );
    expect(capture.deleteCapture).toHaveBeenCalledWith("cap-1");
    expect(catalog).toHaveBeenCalledWith(
      expect.objectContaining({
        attachmentId: "screen.mp4",
        contentType: "video/mp4",
        sizeBytes: 42,
      }),
    );
    const params = (
      execute.mock.calls[0] as unknown as [Array<{ params: unknown[] }>]
    )[0][0].params;
    expect(params[0]).toBe("s1:meeting-screen-video");
    expect(parseMeetingScreenVideo(params[2] as string)).toMatchObject({
      attachmentId: "screen.mp4",
      durationMs: 60_000,
    });
  });

  it("lines the video up with the meeting's recording", () => {
    expect(videoTimeFor(12, 2, 60)).toBe(10);
    expect(videoTimeFor(1, 2, 60)).toBeNull();
    expect(videoTimeFor(70, 2, 60)).toBeNull();
    expect(parseMeetingScreenVideo("{}")).toBeNull();
  });
});
