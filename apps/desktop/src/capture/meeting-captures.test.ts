import { beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  attachmentCopy: vi.fn(),
  attachmentRemove: vi.fn(),
  catalogLocalNoteAttachment: vi.fn(),
  execute: vi.fn(),
  executeTransaction: vi.fn(),
  listCaptures: vi.fn(),
}));

vi.mock("@anlg/plugin-annotate", () => ({ commands: {} }));
vi.mock("@anlg/plugin-capture", () => ({
  commands: { listCaptures: mocks.listCaptures },
}));
vi.mock("@anlg/plugin-fs-sync", () => ({
  commands: {
    attachmentCopy: mocks.attachmentCopy,
    attachmentRemove: mocks.attachmentRemove,
  },
}));
vi.mock("~/db", () => ({
  executeTransaction: mocks.executeTransaction,
  liveQueryClient: { execute: mocks.execute },
  useLiveQuery: vi.fn(),
}));
vi.mock("~/db/write-queue", () => ({
  enqueueDatabaseWrite: (_key: string, write: () => Promise<unknown>) =>
    write(),
}));
vi.mock("~/session/attachments", () => ({
  catalogLocalNoteAttachment: mocks.catalogLocalNoteAttachment,
}));

import {
  annotationAttachable,
  attachToMeeting,
  captureAttachable,
  type MeetingCapture,
  meetingCaptureId,
  refreshMeetingCaptures,
} from "./meeting-captures";

type Entry = Parameters<typeof captureAttachable>[0];
type Annotation = Parameters<typeof annotationAttachable>[0];

const clip = {
  id: "clip",
  kind: "video",
  path: "/Downloads/clip.mp4",
  thumbnailPath: "/library/clip/thumbnail.png",
  createdMs: Date.UTC(2026, 11, 25, 10),
  durationMs: 4_000,
  width: 640,
  height: 480,
} as Entry;

const annotation = {
  id: "2026-12-25-ab",
  createdAtMs: Date.UTC(2026, 11, 25, 10),
  durationMs: 9_000,
  dir: "/annotations/2026-12-25-ab",
  contactSheet: "/annotations/2026-12-25-ab/contact-sheet.png",
  video: "/annotations/2026-12-25-ab/screen.mp4",
  frames: ["/annotations/2026-12-25-ab/frames/frame-01.png"],
  narration: " this button ",
  summary:
    "[Librelog annotation · 9s · /annotations/2026-12-25-ab]\nOpen contact-sheet.png first.\n① 0:01 — this button\n   ⌕ frames/frame-01-detail.png",
} as unknown as Annotation;

const saved = () => {
  const insert = mocks.executeTransaction.mock.calls
    .flatMap(([statements]) => statements)
    .find(({ sql }) => sql.includes("INSERT INTO session_documents"));
  return insert ? (JSON.parse(insert.params[2]) as MeetingCapture) : null;
};

beforeEach(() => {
  vi.resetAllMocks();
  mocks.attachmentCopy.mockImplementation(
    async (_meeting: string, _path: string, name: string) => ({
      status: "ok",
      data: { attachmentId: name, path: name, sizeBytes: 1, sha256: "ab" },
    }),
  );
  mocks.attachmentRemove.mockResolvedValue({ status: "ok", data: null });
  mocks.execute.mockImplementation(async (sql: string) =>
    sql.includes("FROM sessions") ? [{ id: "m1" }] : [],
  );
  mocks.executeTransaction.mockResolvedValue([1]);
});

describe("captures attached to a meeting", () => {
  it("copies a recording and its still into the meeting and lists it", async () => {
    await attachToMeeting("m1", captureAttachable(clip));

    expect(mocks.attachmentCopy.mock.calls).toEqual([
      ["m1", "/Downloads/clip.mp4", "clip.mp4"],
      ["m1", "/library/clip/thumbnail.png", "clip-thumbnail.png"],
    ]);
    expect(mocks.catalogLocalNoteAttachment).toHaveBeenCalledTimes(2);
    expect(saved()).toMatchObject({
      id: meetingCaptureId("m1", "clip"),
      kind: "video",
      attachmentId: "clip.mp4",
      thumbnailId: "clip-thumbnail.png",
      capturedAt: "2026-12-25T10:00:00.000Z",
      durationMs: 4_000,
    });
  });

  it("keeps an annotation's video, frames and words, without the paths retention removes", async () => {
    await attachToMeeting("m1", annotationAttachable(annotation));

    expect(saved()).toMatchObject({
      kind: "annotation",
      attachmentId: "2026-12-25-ab-contact-sheet.png",
      videoId: "2026-12-25-ab-screen.mp4",
      frameIds: ["2026-12-25-ab-frame-01.png"],
      narration: "this button",
      summary: "[Librelog annotation · 9s]\n① 0:01 — this button",
    });
  });

  it("leaves no copies behind when one fails", async () => {
    mocks.attachmentCopy.mockImplementation(
      async (_meeting: string, _path: string, name: string) =>
        name === "clip.mp4"
          ? { status: "ok", data: { attachmentId: name } }
          : { status: "error", error: "disk full" },
    );

    await expect(
      attachToMeeting("m1", captureAttachable(clip)),
    ).rejects.toThrow("disk full");
    expect(saved()).toBeNull();
    expect(mocks.attachmentRemove.mock.calls).toEqual([["m1", "clip.mp4"]]);
  });

  it("puts an edited capture in the place of the copy the meeting has", async () => {
    const before = { ...captureAttachable(clip), attachmentId: "old.mp4" };
    mocks.execute.mockImplementation(async (sql: string) =>
      sql.includes("FROM sessions")
        ? [{ id: "m1" }]
        : sql.includes("SELECT session_id")
          ? [{ session_id: "m1" }]
          : [{ id: "doc", body: JSON.stringify(before) }],
    );
    mocks.listCaptures.mockResolvedValue({ status: "ok", data: [clip] });

    await refreshMeetingCaptures("clip");

    expect(saved()?.attachmentId).toBe("clip.mp4");
    expect(mocks.attachmentRemove.mock.calls).toEqual([["m1", "old.mp4"]]);
  });

  it("copies nothing into a note that was deleted", async () => {
    mocks.execute.mockResolvedValue([]);
    await expect(
      attachToMeeting("m1", captureAttachable(clip)),
    ).rejects.toThrow("no longer exists");
    expect(mocks.attachmentCopy).not.toHaveBeenCalled();
  });

  it("does not bring back a capture removed while it was refreshed", async () => {
    mocks.executeTransaction.mockResolvedValue([0]);
    await attachToMeeting("m1", captureAttachable(clip), {
      onlyIfListed: true,
    });
    expect(mocks.attachmentRemove).toHaveBeenCalledTimes(2);
  });

  it("copies nothing when no meeting has the capture", async () => {
    await refreshMeetingCaptures("clip");
    expect(mocks.listCaptures).not.toHaveBeenCalled();
    expect(mocks.attachmentCopy).not.toHaveBeenCalled();
  });
});
