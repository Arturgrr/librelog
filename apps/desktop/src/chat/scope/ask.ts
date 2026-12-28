import { EMPTY_SCOPE, useQuestionScope } from "./scope";

import { useShell } from "~/contexts/shell";

/** Opens the chat with its answers limited to the notes in a folder. */
export function useAskAboutFolder() {
  const { chat } = useShell();
  return (path: string) => {
    useQuestionScope.setState({ scope: { ...EMPTY_SCOPE, folders: [path] } });
    chat.sendEvent({ type: "OPEN" });
  };
}
