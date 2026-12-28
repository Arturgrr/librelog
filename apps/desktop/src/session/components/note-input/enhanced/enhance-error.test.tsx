import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  generate: vi.fn(),
  isMain: true,
  short: false,
  requestMainEnhance: vi.fn(),
  model: { modelId: "test-model" } as any,
}));

vi.mock("~/ai/contexts", () => ({
  useAITask: (
    selector: (state: { generate: typeof mocks.generate }) => unknown,
  ) => selector({ generate: mocks.generate }),
}));

vi.mock("~/ai/hooks", () => ({
  useLanguageModel: () => mocks.model,
  useSummaryFallbackModel: () => null,
}));

vi.mock("~/ai/task-window-sync", () => ({
  isMainAITaskHostWindow: () => mocks.isMain,
  requestMainEnhance: mocks.requestMainEnhance,
}));

vi.mock("~/session/queries", () => ({
  useEnhancedNote: () => ({ templateId: "template-1" }),
}));

vi.mock("~/session/queries/short-meeting", () => ({
  useIsShortMeeting: () => mocks.short,
}));

vi.mock("~/store/zustand/ai-task/task-configs", () => ({
  createTaskId: () => "enhance-task",
}));

import { EnhanceError } from "./enhance-error";

import { withAIErrorSource } from "~/store/zustand/ai-task/shared/error-source";

function renderError() {
  const queryClient = new QueryClient({
    defaultOptions: { mutations: { retry: false }, queries: { retry: false } },
  });

  return render(
    <QueryClientProvider client={queryClient}>
      <EnhanceError
        sessionId="session-1"
        enhancedNoteId="note-1"
        error={withAIErrorSource(
          new Error("AI generation did not return any text."),
          { kind: "provider", provider: "Anthropic" },
        )}
      />
    </QueryClientProvider>,
  );
}

describe("EnhanceError", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.isMain = true;
    mocks.short = false;
  });

  afterEach(cleanup);

  it("keeps the retry action for other generation failures", () => {
    renderError();

    expect(screen.getByText("Summary generation failed")).toBeTruthy();
    expect(
      screen.getByText("AI generation did not return any text."),
    ).toBeTruthy();

    expect(screen.getByText(/Anthropic/)).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Retry" }));

    expect(mocks.generate).toHaveBeenCalledWith("enhance-task", {
      model: mocks.model,
      fallback: null,
      taskType: "enhance",
      args: {
        sessionId: "session-1",
        enhancedNoteId: "note-1",
        templateId: "template-1",
      },
    });
  });

  it("asks the main window to retry from a popped-out note", () => {
    mocks.isMain = false;
    mocks.short = true;
    renderError();

    fireEvent.click(screen.getByRole("button", { name: "Retry" }));

    expect(mocks.generate).not.toHaveBeenCalled();
    expect(mocks.requestMainEnhance).toHaveBeenCalledWith("session-1", {
      templateId: "template-1",
      targetNoteId: "note-1",
      short: true,
    });
  });
});
