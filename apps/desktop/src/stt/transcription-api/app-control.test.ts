import { describe, expect, it, vi } from "vitest";

vi.mock("@anlg/plugin-windows", () => ({ commands: {} }));
vi.mock("~/annotate/lifecycle", () => ({ annotateFromElsewhere: vi.fn() }));
vi.mock("~/db", () => ({ liveQueryClient: {} }));
vi.mock("~/shared/useNewNote", () => ({}));
vi.mock("~/store/zustand/tabs", () => ({ useTabs: {} }));

const { live } = vi.hoisted(() => ({
  live: {
    status: "active",
    sessionId: "meeting-1",
    mutedBy: { you: false, callApp: true },
  },
}));
vi.mock("~/store/zustand/listener/instance", () => ({
  listenerStore: {
    getState: () => ({
      live,
      setMicMutedByYou: (value: boolean) => {
        live.mutedBy.you = value;
      },
    }),
  },
}));

import { answerAppControl } from "./app-control";

describe("answerAppControl", () => {
  it("mutes your microphone once, however many times it is asked", async () => {
    const changed = async (action: "meeting_mute" | "meeting_unmute") => {
      const outcome = await answerAppControl({ action });
      return [outcome.type === "done" && outcome.changed, live.mutedBy.you];
    };
    expect(await changed("meeting_mute")).toEqual([true, true]);
    expect(await changed("meeting_mute")).toEqual([false, true]);
    expect(await changed("meeting_unmute")).toEqual([true, false]);
    live.status = "inactive";
    expect(await changed("meeting_mute")).toEqual([false, false]);
  });
});
