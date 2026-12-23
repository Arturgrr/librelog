import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import {
  createBrowserMeetingController,
  type RecorderView,
} from "./controller";

const URL = "https://meet.google.com/abc-defg-hij";

function setup(initial: Partial<RecorderView> = {}) {
  const recorder: RecorderView = {
    sessionId: null,
    active: false,
    idle: true,
    paused: false,
    ...initial,
  };
  const deps = {
    recorder: () => recorder,
    record: vi.fn(async (onCreated: (sessionId: string) => void) => {
      onCreated("s1");
      return "s1" as string | null;
    }),
    pause: vi.fn(),
    stop: vi.fn(),
    send: vi.fn(),
    look: vi.fn(),
    claimNotice: vi.fn(() => "recording this"),
    noticePosted: vi.fn(),
    keepsChat: () => false,
    chat: vi.fn(),
    camera: () => null,
    cameraChosen: vi.fn(),
    startTimeoutMs: 1_000,
  };
  const controller = createBrowserMeetingController(deps);
  const becomes = (next: Partial<RecorderView>) => {
    Object.assign(recorder, next);
    controller.follow();
  };
  const click = async (connection = "a") => {
    controller.receive(connection, { type: "meeting_start", url: URL });
    await vi.advanceTimersByTimeAsync(0);
  };
  const told = () => deps.send.mock.calls.map(([, event]) => event.event);
  return { deps, controller, becomes, click, told };
}

describe("browser meeting controller", () => {
  beforeEach(() => void vi.useFakeTimers());
  afterEach(() => void vi.useRealTimers());

  it("records a call from its tab and ends with it", async () => {
    const { deps, controller, becomes, click, told } = setup();
    await click();
    expect(deps.send).not.toHaveBeenCalled();
    becomes({ sessionId: "s1", active: true, idle: false });
    expect(deps.send).toHaveBeenCalledWith("a", {
      event: "started",
      pausable: true,
      chat: false,
      notice: "recording this",
    });
    controller.receive("a", { type: "meeting_pause" });
    expect(deps.pause).toHaveBeenCalledWith(true);
    becomes({ paused: true });
    becomes({ paused: false });
    controller.receive("a", { type: "meeting_detach" });
    expect(deps.stop).toHaveBeenCalledTimes(1);
    becomes({ active: false });
    expect(told()).toEqual(["started", "paused", "resumed", "ended"]);
  });

  it("joins a recording that is on, and leaves it running", async () => {
    const { deps, controller, click, told } = setup({
      sessionId: "s0",
      active: true,
      idle: false,
    });
    await click();
    controller.receive("a", { type: "meeting_detach" });
    expect(deps.record).not.toHaveBeenCalled();
    expect(deps.stop).not.toHaveBeenCalled();
    // The app itself posts the notice for a recording it started.
    expect(deps.claimNotice).not.toHaveBeenCalled();
    expect(told()).toEqual(["started", "detached"]);
  });

  it("stops a recording whose tab left before it began", async () => {
    const { deps, controller, becomes, click } = setup();
    await click();
    controller.receive("a", { type: "meeting_detach" });
    expect(deps.stop).not.toHaveBeenCalled();
    becomes({ sessionId: "s1", active: true, idle: false });
    expect(deps.stop).toHaveBeenCalledTimes(1);
  });

  it("says so when the recording never starts, and follows one tab only", async () => {
    const { deps, click } = setup();
    await click("a");
    await click("b");
    expect(deps.send).toHaveBeenLastCalledWith(
      "b",
      expect.objectContaining({ event: "error" }),
    );
    await vi.advanceTimersByTimeAsync(1_000);
    expect(deps.send).toHaveBeenLastCalledWith(
      "a",
      expect.objectContaining({ event: "error" }),
    );
  });

  it("takes the call's chat only while it is recording", async () => {
    const { deps, controller, becomes, click } = setup();
    const messages = [
      { sender: "Ana", timestamp: "10:42", text: "hi", links: [] },
    ];
    const report = () =>
      controller.receive("a", { type: "meeting_chat_messages", messages });
    await click();
    report();
    expect(deps.chat).not.toHaveBeenCalled();
    becomes({ sessionId: "s1", active: true, idle: false });
    report();
    controller.receive("a", { type: "meeting_stop" });
    report();
    expect(deps.chat).toHaveBeenCalledTimes(1);
    expect(deps.chat).toHaveBeenCalledWith("s1", URL, messages);
  });

  it("turns the page's reports into who was speaking", async () => {
    const { deps, controller, click } = setup({
      sessionId: "s0",
      active: true,
      idle: false,
    });
    await click();
    const at = Date.now();
    controller.receive("a", {
      type: "meeting_cues",
      events: [
        {
          kind: "roster",
          at,
          selfId: "p1",
          participants: [
            { participantId: "p1", name: "Me" },
            { participantId: "p2", name: "Ana" },
          ],
        },
        { kind: "speaker", at: at + 60_000, participantId: "p2" },
        { kind: "heartbeat", at, meetingCode: "zzz-zzzz-zzz" },
      ],
    });
    expect(deps.look).toHaveBeenCalledTimes(2);
    // A clock that runs ahead can't write into the future.
    expect(deps.look).toHaveBeenLastCalledWith("s0", at, {
      people: [
        { name: "Me", isSelf: true },
        { name: "Ana", isSelf: false },
      ],
      speaking: 1,
    });
  });
});
