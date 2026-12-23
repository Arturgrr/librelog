import { act, renderHook, waitFor } from "@testing-library/react";
import type { ChatStatus } from "ai";
import { expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => {
  const ok = (data: unknown) => vi.fn(async () => ({ status: "ok", data }));
  return {
    hear: null as null | ((update: { type: string }) => void),
    live: { status: "inactive", loading: false },
    startVoiceTurn: vi.fn(async (...args: unknown[]) => {
      mocks.hear = (args[5] as { onmessage: typeof mocks.hear }).onmessage;
      return { status: "ok", data: null };
    }),
    stopRecording: ok({ filePath: "/tmp/turn.wav", speech: "detected" }),
    cancelRecording: ok(null),
    discardRecording: ok(null),
    say: vi.fn(async (_text: string, _language: string) => {}),
    toast: Object.assign(vi.fn(), { error: vi.fn(), warning: vi.fn() }),
  };
});

vi.mock("@tauri-apps/api/core", () => ({
  Channel: class {
    constructor(public onmessage: (event: unknown) => void) {}
  },
}));
vi.mock("@anlg/plugin-dictation", () => ({
  commands: { ...mocks, detectDictationLanguage: async () => "pt" },
}));
vi.mock("@anlg/plugin-permissions", () => ({
  commands: { checkPermission: async () => ({ status: "ok", data: "denied" }) },
}));
vi.mock("@anlg/ui/components/ui/toast", () => ({ toast: mocks.toast }));
vi.mock("./speech", () => ({
  systemSpeaker: async () => ({ say: mocks.say, hush: vi.fn() }),
}));
vi.mock("~/shared/config", () => ({
  useConfigValue: (key: string) =>
    ({ ai_language: "en", spoken_languages: ["pt"] })[key] ?? null,
}));
vi.mock("~/store/zustand/listener/instance", () => ({
  listenerStore: {
    getState: () => ({ live: mocks.live }),
    subscribe: () => () => {},
  },
}));
vi.mock("~/stt/microphone-priority", () => ({ useMicrophoneDevice: () => "" }));
vi.mock("~/stt/useRunBatch", () => ({
  useRunBatch:
    () =>
    async (_: string, options: { handlePersist: (words: unknown) => void }) =>
      options.handlePersist([{ text: " O que decidimos?", start_ms: 0 }]),
}));

import { useVoiceChat } from "./state";
import { useVoiceConversation } from "./use-voice-chat";

import type { AnlgUIMessage } from "~/chat/types";
import { useTabs } from "~/store/zustand/tabs";

const message = (id: string, role: "user" | "assistant", text: string) =>
  ({ id, role, parts: [{ type: "text", text }] }) as AnlgUIMessage;

it("sends what was said, reads the answer and keeps no audio", async () => {
  useTabs.setState({ chatMode: "FloatingOpen" });
  const send = vi.fn();
  const chat = (messages: AnlgUIMessage[], status: ChatStatus) => ({
    messages,
    status,
    send,
    stopAnswer: vi.fn(),
  });
  const { result, rerender, unmount } = renderHook(useVoiceConversation, {
    initialProps: chat([], "ready"),
  });
  // It never opens the microphone by itself, nor over a meeting.
  mocks.live.status = "active";
  act(() => result.current.start());
  expect(mocks.startVoiceTurn).not.toHaveBeenCalled();
  mocks.live.status = "inactive";

  // Nor once a meeting began while it was looking for a voice.
  act(() => result.current.start());
  mocks.live.status = "active";
  await act(() => new Promise((done) => setTimeout(done, 20)));
  expect(mocks.startVoiceTurn).not.toHaveBeenCalled();
  mocks.live.status = "inactive";

  act(() => result.current.start());
  await waitFor(() => expect(useVoiceChat.getState().state).toBe("listening"));
  act(() => {
    mocks.hear?.({ type: "speechStarted" });
    mocks.hear?.({ type: "silence" });
  });
  await waitFor(() => expect(send).toHaveBeenCalledWith("O que decidimos?"));
  expect(mocks.discardRecording).toHaveBeenCalledWith("/tmp/turn.wav");

  const question = message("q", "user", "O que decidimos?");
  const answer = message("a", "assistant", "Lançar na sexta.");
  rerender(chat([question, answer], "ready"));
  await waitFor(() =>
    expect(mocks.say).toHaveBeenCalledWith("Lançar na sexta.", "pt"),
  );
  await waitFor(() => expect(mocks.startVoiceTurn).toHaveBeenCalledTimes(2));

  unmount();
  await waitFor(() => expect(mocks.cancelRecording).toHaveBeenCalled());
  expect(useVoiceChat.getState().state).toBeNull();
});
