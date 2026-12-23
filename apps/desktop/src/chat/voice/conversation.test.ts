import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import {
  QUIET_LIMIT_MS,
  type TurnUpdate,
  VoiceConversation,
  type VoiceEnd,
  type VoiceState,
} from "./conversation";
import { takeSentences } from "./speakable";

function setup({ canInterrupt = false } = {}) {
  const world = {
    /** The open microphone, and whether the echo is taken out of it. */
    microphone: null as null | {
      withoutEcho: boolean;
      hear: (update: TurnUpdate) => void;
    },
    said: "What did we decide?",
    sent: [] as string[],
    spoken: [] as string[],
    speaking: null as null | (() => void),
    states: [] as VoiceState[],
    ended: null as VoiceEnd | null,
    stopAnswer: vi.fn(),
  };
  const conversation = new VoiceConversation({
    canInterrupt,
    listen: async (withoutEcho, hear) => {
      if (world.microphone) throw new Error("already recording");
      if (world.speaking && !withoutEcho) throw new Error("hears itself");
      world.microphone = { withoutEcho, hear };
    },
    cancel: async () => {
      world.microphone = null;
    },
    transcribe: async () => {
      world.microphone = null;
      return world.said;
    },
    send: (text) => world.sent.push(text),
    stopAnswer: world.stopAnswer,
    say: (sentence) =>
      new Promise((resolve) => {
        world.spoken.push(sentence);
        world.speaking = () => {
          world.speaking = null;
          resolve();
        };
      }),
    hush: () => world.speaking?.(),
    onState: (state) => world.states.push(state),
    onEnd: (end) => {
      world.ended = end;
    },
  });
  const settle = () => vi.advanceTimersByTimeAsync(400);
  const ask = async () => {
    world.microphone?.hear("speechStarted");
    world.microphone?.hear("ended");
    await settle();
  };
  return { world, conversation, settle, ask };
}

describe("VoiceConversation", () => {
  beforeEach(() => void vi.useFakeTimers());
  afterEach(() => void vi.useRealTimers());

  it("asks, reads the answer as it is written, and listens again", async () => {
    const { world, conversation, settle, ask } = setup();
    conversation.answer({ id: "old", text: "Old answer.", done: true });
    void conversation.start();
    await settle();
    await ask();
    expect(world.sent).toEqual(["What did we decide?"]);
    // The answer before this question is not read again.
    conversation.answer({ id: "old", text: "Old answer.", done: true });
    conversation.answer({ id: "a", text: "To ship. On", done: false });
    await settle();
    expect(world.spoken).toEqual(["To ship."]);
    expect(world.microphone).toBeNull();
    world.speaking?.();
    conversation.answer({ id: "a", text: "To ship. On Friday", done: true });
    await settle();
    expect(world.spoken).toEqual(["To ship.", "On Friday"]);
    world.speaking?.();
    await settle();
    expect(world.microphone?.withoutEcho).toBe(false);
    expect(world.states).toEqual([
      "listening",
      "hearing",
      "thinking",
      "speaking",
      "starting",
      "listening",
    ]);
  });

  it("stops reading when talked over, and sends that instead", async () => {
    const { world, conversation, settle, ask } = setup({ canInterrupt: true });
    void conversation.start();
    await settle();
    await ask();
    conversation.answer({ id: "a", text: "To ship. Then", done: false });
    await settle();
    expect(world.microphone?.withoutEcho).toBe(true);
    world.said = "Wait, who decided?";
    await ask();
    expect(world.speaking).toBeNull();
    expect(world.stopAnswer).toHaveBeenCalledOnce();
    expect(world.sent).toEqual(["What did we decide?", "Wait, who decided?"]);
    conversation.answer({ id: "a", text: "To ship. Then rest.", done: true });
    await settle();
    expect(world.spoken).toEqual(["To ship."]);
  });

  it("gives the microphone to a dictation and goes on after it", async () => {
    const { world, conversation, settle, ask } = setup();
    void conversation.start();
    await settle();
    await ask();
    conversation.answer({ id: "a", text: "To ship.", done: true });
    await settle();
    conversation.pause();
    await settle();
    expect(world.speaking).toBeNull();
    expect(world.microphone).toBeNull();
    expect(world.states[world.states.length - 1]).toBe("paused");
    conversation.resume();
    await settle();
    expect(world.spoken).toEqual(["To ship.", "To ship."]);
  });

  it("closes the microphone when nobody talks, or when ended", async () => {
    const { world, conversation, settle } = setup();
    void conversation.start();
    await settle();
    await vi.advanceTimersByTimeAsync(QUIET_LIMIT_MS);
    expect(world.ended).toEqual({ reason: "quiet" });
    expect(world.microphone).toBeNull();

    const second = setup();
    void second.conversation.start();
    second.conversation.end();
    await second.settle();
    expect(second.world.microphone).toBeNull();
  });
});

describe("takeSentences", () => {
  it("reads whole sentences, without Markdown, code or sources", () => {
    const text =
      "## Decisions\n- **Ship** on [Friday](https://x.y) [m:abc@01:02].\n```js\nrun()";
    const first = takeSentences(text, 0, false);
    expect(first.sentences).toEqual(["Decisions", "Ship on Friday."]);
    const rest = takeSentences(`${text}\n\`\`\`\nDone`, first.end, true);
    expect(rest.sentences).toEqual(["Done"]);
  });
});
