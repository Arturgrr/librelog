import { describe, expect, it } from "vitest";

import { answerDictationControl } from "./dictation-control";

import type { DictationPrint, useDictationStatus } from "~/dictation/state";

type Status = ReturnType<typeof useDictationStatus.getState>;

function status(overrides: Partial<Status> = {}): Status {
  return {
    capturingShortcut: false,
    shortcutsPaused: false,
    phase: "idle",
    capturing: false,
    pending: 0,
    error: null,
    lastTranscript: "",
    lastHeard: "",
    ready: true,
    retry: 0,
    cancel: null,
    control: null,
    ...overrides,
  };
}

describe("dictation commands from the local API", () => {
  it("refuses commands while dictation is off and answers status anyway", async () => {
    const prints = new Map<string, DictationPrint>();
    const off = { enabled: false, status: () => status(), prints };
    expect(
      await answerDictationControl(
        { id: "a", action: "start", print: false, microphone: null },
        off,
      ),
    ).toMatchObject({ type: "failed", code: "dictation_off" });
    expect(
      await answerDictationControl(
        { id: "b", action: "status", print: false, microphone: null },
        off,
      ),
    ).toMatchObject({
      type: "done",
      changed: false,
      state: { enabled: false, phase: "idle" },
    });
  });

  it("answers a printing start with the dictation's text once it ends", async () => {
    const prints = new Map<string, DictationPrint>();
    let started: DictationPrint | undefined;
    const current = status({
      control: {
        run: async (command, print) => {
          expect(command).toBe("start");
          started = print;
          return true;
        },
        stopHeard: () => {},
        abandon: () => {},
      },
    });
    const answer = answerDictationControl(
      { id: "p", action: "start", print: true, microphone: null },
      { enabled: true, status: () => current, prints },
    );
    expect(prints.get("p")).toBe(started);
    started?.settle({ type: "printed", text: "Hello.", rawText: "hello" });
    expect(await answer).toMatchObject({
      type: "printed",
      text: "Hello.",
      rawText: "hello",
    });
    expect(prints.size).toBe(0);
  });
});
