import { createFileRoute } from "@tanstack/react-router";

import { DictationPickerScreen } from "~/dictation/picker-screen";

export const Route = createFileRoute("/app/dictation-picker")({
  component: DictationPickerScreen,
});
