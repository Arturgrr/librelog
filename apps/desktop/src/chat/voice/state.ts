import { create } from "zustand";

import { commands as windows } from "@anlg/plugin-windows";

import type { VoiceState } from "./conversation";

import { useTabs } from "~/store/zustand/tabs";

/** A request older than this no longer opens the microphone. */
const REQUEST_MS = 5_000;

export const useVoiceChat = create<{
  /** Null while there is no conversation. */
  state: VoiceState | null;
  end: (() => void) | null;
  /** When the shortcut asked the chat to start one. */
  requestedAt: number | null;
}>(() => ({ state: null, end: null, requestedAt: null }));

/** Starts talking with the chat, opening it first, or ends it. */
export function toggleVoiceChat() {
  const { end } = useVoiceChat.getState();
  if (end) {
    end();
    return;
  }
  void windows.windowShow({ type: "main" });
  const { chatMode, transitionChatMode } = useTabs.getState();
  if (chatMode === "FloatingClosed") transitionChatMode({ type: "OPEN" });
  useVoiceChat.setState({ requestedAt: Date.now() });
}

/** Whether the shortcut just asked for a conversation; asked for once. */
export function takeVoiceChatRequest() {
  const { requestedAt } = useVoiceChat.getState();
  if (requestedAt === null) return false;
  useVoiceChat.setState({ requestedAt: null });
  return Date.now() - requestedAt < REQUEST_MS;
}
