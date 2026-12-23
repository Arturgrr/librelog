// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import vm from "node:vm";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

type Message = {
  sender: string | null;
  timestamp: string | null;
  text: string;
  links: string[];
};

const reader = () =>
  (
    globalThis as unknown as {
      librelogMeetingChatReader?: { read(): Message[] | null; stop(): void };
    }
  ).librelogMeetingChatReader!;

/** A Meet call with its chat panel open. The class names are made up, as Meet's change. */
function page(messages: string, label = "Send a message") {
  document.body.innerHTML = `
    <main>
      <button aria-label="Leave call"></button>
      <div data-participant-id="1"><span data-self-name="John Jeong">You</span></div>
      <button aria-label="Chat with everyone">chat</button>
    </main>
    <aside>
      <div><h2>In-call messages</h2><button aria-label="Close"><i>close</i></button></div>
      <div>
        <div>Messages won't be saved when the call ends. <a href="https://support.google.com/meet">Learn more</a></div>
        <div aria-live="polite">${messages}</div>
        <div><textarea aria-label="${label}"></textarea><button aria-label="Send a message"></button></div>
      </div>
    </aside>`;
}

const GROUPED = `
  <div class="g"><div class="h"><div>Ada Lovelace</div><div>10:42\u202fAM</div></div>
    <div><div>The plan: <a href="https://www.google.com/url?q=https://example.com/plan?a%3D1">example.com/plan</a></div>
      <span role="tooltip">Pin message</span><button><i>keep</i></button></div>
    <div><div>Second <b>one</b></div></div></div>
  <div class="g"><div class="h"><div>10:43\u202fAM</div></div><div><div>10:30</div></div></div>`;

function start() {
  const sendMessage = vi.fn((_: { type: string; messages: Message[] }) =>
    Promise.resolve(),
  );
  vi.stubGlobal("chrome", { runtime: { sendMessage } });
  vm.runInThisContext(
    readFileSync(
      resolve(import.meta.dirname, "../extension/meeting-chat-reader.js"),
      "utf8",
    ),
  );
  return sendMessage;
}

beforeEach(() => {
  vi.useFakeTimers();
  window.history.replaceState(null, "", "/abc-defg-hij");
});
afterEach(() => {
  reader()?.stop();
  Reflect.deleteProperty(globalThis, "librelogMeetingChatReader");
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

it("reads who wrote what and when from the open panel", () => {
  page(GROUPED);
  const sendMessage = start();
  expect(sendMessage).toHaveBeenCalledWith({
    type: "librelog_meeting_chat_messages",
    messages: [
      {
        sender: "Ada Lovelace",
        timestamp: "10:42 AM",
        text: "The plan: https://example.com/plan?a=1",
        links: ["https://example.com/plan?a=1"],
      },
      {
        sender: "Ada Lovelace",
        timestamp: "10:42 AM",
        text: "Second one",
        links: [],
      },
      { sender: null, timestamp: "10:43 AM", text: "10:30", links: [] },
    ],
  });
});

it("reads a header in one line, a flat list and marked messages", () => {
  page(
    "<div><span>Ada</span><span>14:05</span></div><p>hello</p><div>You</div><div>14:06</div><div>hi Ada</div>",
    "Enviar uma mensagem",
  );
  start();
  const short = () =>
    reader()
      .read()!
      .map(({ sender, timestamp, text }) => [sender, timestamp, text]);
  expect(short()).toEqual([
    ["Ada", "14:05", "hello"],
    ["You", "14:06", "hi Ada"],
  ]);
  page(
    '<div><div>Ada</div><div>14:05</div></div><div data-message-id="1"><p>one</p><p>14:00</p></div>',
  );
  expect(short()).toEqual([["Ada", "14:05", "one\n14:00"]]);
});

it("leaves a closed chat closed and stops with the call", () => {
  page(GROUPED);
  document.querySelector("aside")!.remove();
  const clicks = vi.fn();
  document.addEventListener("click", clicks);
  const sendMessage = start();
  vi.advanceTimersByTime(10_000);
  expect(sendMessage).not.toHaveBeenCalled();
  expect(clicks).not.toHaveBeenCalled();
  page(GROUPED);
  vi.advanceTimersByTime(1_000);
  expect(sendMessage).toHaveBeenCalledTimes(1);
  window.history.replaceState(null, "", "/xxx-yyyy-zzz");
  vi.advanceTimersByTime(20_000);
  expect(sendMessage).toHaveBeenCalledTimes(1);
});

it("sends only the latest messages that fit in one native message", () => {
  page(
    `<div><div>Ada</div><div>14:05</div></div>${Array.from({ length: 200 }, (_, i) => `<div>${i} ${"é".repeat(3_000)}</div>`).join("")}`,
  );
  const [{ messages }] = start().mock.calls[0];
  expect(
    new TextEncoder().encode(JSON.stringify(messages)).length,
  ).toBeLessThan(128 * 1024);
  expect(messages.at(-1)!.text.startsWith("199 ")).toBe(true);
  expect(messages.at(-1)!.text).toHaveLength(2_000);
});
