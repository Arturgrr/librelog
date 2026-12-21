import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

vi.mock("~/db", () => ({ liveQueryClient: { execute: vi.fn() } }));
vi.mock("~/store/zustand/listener/instance", () => ({ listenerStore: {} }));
vi.mock("~/store/zustand/tabs", () => ({ useTabs: {} }));
vi.mock("@anlg/ui/components/ui/toast", () => ({
  toast: Object.assign(vi.fn(), { info: vi.fn(), dismiss: vi.fn() }),
}));

import {
  FORGOT_TO_RECORD_COUNTDOWN_SECONDS,
  type ForgotToRecordDeps,
  offerToRecordOpenNote,
} from "./forgot-to-record";

function deps(overrides: Partial<ForgotToRecordDeps> = {}) {
  return {
    openNote: vi.fn(() => "note-1"),
    idle: vi.fn(() => true),
    recorded: vi.fn(async () => false),
    record: vi.fn(),
    show: vi.fn(),
    dismiss: vi.fn(),
    ...overrides,
  };
}

describe("recording a note you forgot to record", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  test("counts down, then records the open note", async () => {
    const d = deps();
    await expect(offerToRecordOpenNote(d)).resolves.toBe(true);
    expect(d.show).toHaveBeenCalledWith(
      FORGOT_TO_RECORD_COUNTDOWN_SECONDS,
      expect.any(Function),
    );
    await vi.advanceTimersByTimeAsync(4_000);
    expect(d.record).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1_000);
    expect(d.record).toHaveBeenCalledWith("note-1");
    expect(d.dismiss).toHaveBeenCalled();
  });

  test("records nothing once cancelled", async () => {
    const d = deps();
    await offerToRecordOpenNote(d);
    const cancel = vi.mocked(d.show).mock.calls[0]![1];
    cancel();
    await vi.advanceTimersByTimeAsync(6_000);
    expect(d.record).not.toHaveBeenCalled();
  });

  test("offers nothing for a recorded note, no note, or while recording", async () => {
    await expect(
      offerToRecordOpenNote(deps({ recorded: vi.fn(async () => true) })),
    ).resolves.toBe(false);
    await expect(
      offerToRecordOpenNote(deps({ openNote: vi.fn(() => null) })),
    ).resolves.toBe(false);
    await expect(
      offerToRecordOpenNote(deps({ idle: vi.fn(() => false) })),
    ).resolves.toBe(false);
  });

  test("records nothing when the note was left during the countdown", async () => {
    let open: string | null = "note-1";
    const d = deps({ openNote: vi.fn(() => open) });
    await offerToRecordOpenNote(d);
    open = "note-2";
    await vi.advanceTimersByTimeAsync(5_000);
    expect(d.record).not.toHaveBeenCalled();
  });
});
