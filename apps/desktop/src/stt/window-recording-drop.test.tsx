import { act, cleanup, render } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";

const { appendDroppedRecording, importDroppedRecording } = vi.hoisted(() => ({
  appendDroppedRecording: vi.fn(async () => null),
  importDroppedRecording: vi.fn(async (input: { fileName: string }) => ({
    source: input.fileName,
    meeting_id: "meeting",
    error: null,
  })),
}));

vi.mock("@anlg/plugin-db", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@anlg/plugin-db")>()),
  appendDroppedRecording,
  importDroppedRecording,
}));
vi.mock("@anlg/ui/components/ui/toast", () => ({
  toast: { success: vi.fn(), error: vi.fn() },
}));

import { chunkRanges, WindowRecordingDrop } from "./window-recording-drop";

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

function drop(files: File[], prevented = false) {
  const event = new Event("drop", { bubbles: true, cancelable: true });
  Object.defineProperty(event, "dataTransfer", {
    value: { types: ["Files"], files },
  });
  if (prevented) event.preventDefault();
  window.dispatchEvent(event);
}

test("queues dropped audio and video as new notes, skipping other files", async () => {
  render(<WindowRecordingDrop />);
  await act(async () => {
    drop([
      new File(["abc"], "standup.m4a"),
      new File(["abc"], "demo.mov"),
      new File(["abc"], "notes.pdf"),
    ]);
  });

  await vi.waitFor(() =>
    expect(
      importDroppedRecording.mock.calls.map(([input]) => input.fileName),
    ).toEqual(["standup.m4a", "demo.mov"]),
  );
  expect(appendDroppedRecording).toHaveBeenCalledWith(
    expect.objectContaining({
      fileName: "standup.m4a",
      chunk: "YWJj",
      first: true,
    }),
  );
});

test("leaves a drop that the page already handled", async () => {
  render(<WindowRecordingDrop />);
  await act(async () => {
    drop([new File(["abc"], "standup.m4a")], true);
  });

  expect(appendDroppedRecording).not.toHaveBeenCalled();
});

test("chunkRanges covers the file in order, the last chunk short", () => {
  expect(chunkRanges(10, 4)).toEqual([
    [0, 4],
    [4, 8],
    [8, 10],
  ]);
  expect(chunkRanges(0, 4)).toEqual([]);
});
