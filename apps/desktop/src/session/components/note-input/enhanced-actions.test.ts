import { act, renderHook } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  fallback: {
    model: { id: "fallback" },
    llm: { provider: "openai", model: "b" },
  },
  model: null as unknown,
  modelFor: vi.fn(),
  start: vi.fn(),
  toastError: vi.fn(),
  toastInfo: vi.fn(),
  isMainWindow: true,
  requestMainEnhance: vi.fn(),
  snapshot: null as unknown,
}));

vi.mock("@anlg/ui/components/ui/toast", () => ({
  toast: { error: mocks.toastError, info: mocks.toastInfo },
}));

vi.mock("~/ai/hooks", () => ({
  useAITaskTask: () => ({
    isGenerating: false,
    isError: false,
    error: null,
    start: mocks.start,
    cancel: vi.fn(),
  }),
  useLanguageModel: () => mocks.model,
  useLanguageModelFactory: () => mocks.modelFor,
  useSummaryFallbackModel: () => mocks.fallback,
}));

vi.mock("~/ai/task-window-sync", () => ({
  isMainAITaskHostWindow: () => mocks.isMainWindow,
  requestMainAITaskCancel: vi.fn(),
  requestMainEnhance: mocks.requestMainEnhance,
}));

vi.mock("~/session/content-queries", () => ({
  loadSessionContentSnapshot: () => Promise.resolve(mocks.snapshot),
}));

vi.mock("~/session/queries", () => ({
  useEnhancedNote: () => ({ templateId: "template-1" }),
}));

import { useEnhancedNoteActions } from "./enhanced-actions";

function renderActions() {
  return renderHook(() =>
    useEnhancedNoteActions({
      enhancedNoteId: "summary-1",
      sessionId: "session-1",
    }),
  );
}

describe("useEnhancedNoteActions", () => {
  beforeEach(() => {
    mocks.model = null;
    mocks.isMainWindow = true;
    mocks.snapshot = null;
    mocks.start.mockReset();
    mocks.toastError.mockReset();
    mocks.toastInfo.mockReset();
    mocks.requestMainEnhance.mockReset();
    mocks.modelFor.mockReset();
  });

  it("regenerates once with the chosen model and instruction", async () => {
    mocks.model = { id: "configured" };
    const chosen = { id: "chosen" };
    mocks.modelFor.mockReturnValue(chosen);

    const { result } = renderActions();

    await act(() =>
      result.current.onRegenerate(null, {
        instruction: " shorter ",
        model: { provider: "openai", model: "gpt-x" },
      }),
    );

    expect(mocks.modelFor).toHaveBeenCalledWith({
      provider: "openai",
      model: "gpt-x",
    });
    expect(mocks.start).toHaveBeenCalledWith({
      model: chosen,
      fallback: mocks.fallback,
      args: {
        sessionId: "session-1",
        enhancedNoteId: "summary-1",
        templateId: "template-1",
        instruction: "shorter",
      },
    });
  });

  it("shows a toast without entering an error state when Intelligence is not configured", async () => {
    const { result } = renderActions();

    await act(() => result.current.onRegenerate(null));

    expect(mocks.toastError).toHaveBeenCalledWith(
      "Set up Intelligence in Settings before regenerating this summary.",
    );
    expect(mocks.start).not.toHaveBeenCalled();
    expect(result.current.isError).toBe(false);
    expect(result.current.error).toBeNull();
  });

  it("shows the too-short toast instead of forwarding to main from a standalone window", async () => {
    mocks.model = { id: "model-1" };
    mocks.isMainWindow = false;
    mocks.snapshot = {
      transcripts: [{ words: [{ text: "hi" }, { text: "there" }] }],
    };

    const { result } = renderActions();

    await act(() => result.current.onRegenerate(null));

    expect(mocks.toastInfo).toHaveBeenCalledWith(
      "This meeting is short",
      expect.objectContaining({ id: "auto-summary-too-short-session-1" }),
    );
    expect(mocks.requestMainEnhance).not.toHaveBeenCalled();
    expect(mocks.start).not.toHaveBeenCalled();
  });

  it("forwards eligible sessions to the main window", async () => {
    mocks.model = { id: "model-1" };
    mocks.isMainWindow = false;
    mocks.snapshot = {
      transcripts: [
        {
          words: Array.from({ length: 40 }, (_, index) => ({
            text: `word-${index}`,
          })),
        },
      ],
    };

    const { result } = renderActions();

    await act(() => result.current.onRegenerate(null));

    expect(mocks.toastInfo).not.toHaveBeenCalled();
    expect(mocks.requestMainEnhance).toHaveBeenCalledWith("session-1", {
      templateId: "template-1",
      targetNoteId: "summary-1",
    });
    expect(mocks.start).not.toHaveBeenCalled();
  });
});
