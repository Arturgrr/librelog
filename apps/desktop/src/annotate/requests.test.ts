import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { createAnnotationRequests, REQUEST_EXPIRES_MS } from "./requests";

const request = (id: string) => ({ id, message: "Show the bug", from: null });

function setup(unavailable: string | null = null) {
  const report = vi.fn();
  const show = vi.fn();
  const hide = vi.fn();
  const requests = createAnnotationRequests({
    report,
    show,
    hide,
    unavailable: () => unavailable,
  });
  return { requests, report, show, hide };
}

describe("annotation requests", () => {
  beforeEach(() => void vi.useFakeTimers());
  afterEach(() => void vi.useRealTimers());

  it("is answered by the annotation the person records after it was asked", () => {
    const { requests, report, show } = setup();
    requests.ask(request("a"), "idle");
    expect(show).toHaveBeenCalledOnce();
    expect(report).not.toHaveBeenCalled();

    for (const phase of [
      "starting",
      "recording",
      "finishing",
      "transcribing",
    ] as const) {
      requests.onPhase(phase);
    }
    requests.ready("annotation-1");
    requests.onPhase("idle");
    expect(report.mock.calls).toEqual([
      ["a", { state: "recording" }],
      ["a", { state: "preparing" }],
      ["a", { state: "done", annotation_id: "annotation-1" }],
    ]);
    expect(requests.pending).toBeNull();
  });

  it("is declined by its button or a discarded recording, and a failed start leaves it asked", () => {
    const { requests, report } = setup();
    requests.ask(request("a"), "idle");
    requests.onPhase("starting");
    requests.onPhase("idle");
    expect(requests.pending?.id).toBe("a");
    requests.decline("other");
    requests.decline("a");
    expect(report).toHaveBeenLastCalledWith("a", { state: "declined" });

    requests.ask(request("b"), "idle");
    requests.onPhase("recording");
    requests.decline("b");
    expect(report).toHaveBeenLastCalledWith("b", { state: "recording" });
    requests.onPhase("idle");
    expect(report).toHaveBeenLastCalledWith("b", { state: "declined" });
  });

  it("expires, gives way to a newer one, and fails while Annotate can't record", () => {
    const { requests, report, hide } = setup();
    requests.ask(request("a"), "idle");
    requests.ask(request("b"), "idle");
    expect(hide).toHaveBeenCalledWith(request("a"));
    vi.advanceTimersByTime(REQUEST_EXPIRES_MS);
    expect(report.mock.calls).toEqual([["b", { state: "expired" }]]);

    requests.ask(request("c"), "recording");
    expect(report).toHaveBeenLastCalledWith(
      "c",
      expect.objectContaining({ state: "failed" }),
    );
    const off = setup("Annotate is off.");
    off.requests.ask(request("d"), "idle");
    expect(off.show).not.toHaveBeenCalled();
    expect(off.report).toHaveBeenCalledWith("d", {
      state: "failed",
      message: "Annotate is off.",
    });
  });
});
