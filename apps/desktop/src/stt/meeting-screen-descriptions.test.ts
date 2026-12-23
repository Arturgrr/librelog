import { expect, it, vi } from "vitest";

import { createScreenDescriber } from "./meeting-screen-descriptions";

vi.mock("~/stt/meeting-screen-records", () => ({}));

const job = (id: string) => ({
  sessionId: "s",
  record: {
    id,
    attachmentId: `${id}.jpg`,
    platform: null,
    width: 1,
    height: 1,
    capturedAt: "2026-12-23T10:00:00Z",
  },
  jpeg: [1, 2, 3],
});

it("sends no picture while descriptions are off, and none waiting once they are turned off", async () => {
  let on = false;
  const save = vi.fn(async () => {});
  const generate = vi.fn(async () => {
    on = false;
    return { text: " A chart " };
  });
  const describe = createScreenDescriber({
    chosen: () => (on ? { model: "m" as never, name: "ollama/gemma3" } : null),
    save,
    generate: generate as never,
  });
  describe(job("a"));
  expect(generate).not.toHaveBeenCalled();

  on = true;
  describe(job("b"));
  describe(job("c"));
  await vi.waitFor(() => expect(save).toHaveBeenCalledOnce());
  await Promise.resolve();
  expect(generate).toHaveBeenCalledOnce();
  expect(save).toHaveBeenCalledWith(
    "s",
    "b",
    expect.objectContaining({ text: "A chart", model: "ollama/gemma3" }),
  );
});
