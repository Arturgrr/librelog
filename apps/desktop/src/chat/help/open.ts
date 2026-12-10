import { useChatContext } from "~/chat/state/chat-context";
import { useTabs } from "~/store/zustand/tabs";

/** Opens the chat in Help, where it answers questions about Librelog. */
export function openHelpChat() {
  useChatContext.getState().setHelp(true);
  const { chatMode, transitionChatMode } = useTabs.getState();
  if (chatMode !== "RightPanelOpen") transitionChatMode({ type: "OPEN" });
}
