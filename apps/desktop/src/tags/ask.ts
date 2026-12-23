import { EMPTY_SCOPE, useQuestionScope } from "~/chat/scope/scope";
import { useShell } from "~/contexts/shell";

/** Opens the chat with its answers limited to the notes with a tag. */
export function useAskAboutTag() {
  const { chat } = useShell();
  return (tag: string) => {
    useQuestionScope.setState({ scope: { ...EMPTY_SCOPE, tags: [tag] } });
    chat.sendEvent({ type: "OPEN" });
  };
}
