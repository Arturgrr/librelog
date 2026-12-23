import { describe, expect, it } from "vitest";

import { APP_MARK_LAG, type CallLook, CallSpeakerLog } from "./call-speakers";

const look = (speaking: number | null): CallLook => ({
  people: [
    { name: "Me", isSelf: true },
    { name: "Ana", isSelf: false },
    { name: "Bruno", isSelf: false },
  ],
  speaking,
});

describe("who was seen speaking on a call", () => {
  it("keeps each stretch under the other person's name, moved back to the speech", () => {
    const log = new CallSpeakerLog();
    for (const [at, speaking] of [
      [10_000, 1],
      [10_500, 1],
      [12_000, 2],
      [13_000, 0],
      [13_500, null],
    ] as const) {
      log.look(at, look(speaking), APP_MARK_LAG);
    }
    expect(log.take()).toEqual([
      { name: "Ana", spans: [[9_500, 11_000]] },
      { name: "Bruno", spans: [[11_500, 12_000]] },
    ]);
    expect(log.take()).toBeNull();
  });

  it("does not stretch a mark over a time nobody looked", () => {
    const log = new CallSpeakerLog();
    log.look(10_000, look(1), APP_MARK_LAG);
    log.look(60_000, look(1), APP_MARK_LAG);
    log.release();
    expect(log.take()?.[0]).toEqual({
      name: "Ana",
      spans: [
        [9_500, 10_000],
        [59_500, 60_000],
      ],
    });
  });

  it("goes on from what the session already has", () => {
    const log = new CallSpeakerLog([{ name: "Ana", spans: [[1, 2]] }]);
    log.look(10_000, look(null), APP_MARK_LAG);
    expect(log.take()).toEqual([
      { name: "Ana", spans: [[1, 2]] },
      { name: "Bruno", spans: [] },
    ]);
  });
});
