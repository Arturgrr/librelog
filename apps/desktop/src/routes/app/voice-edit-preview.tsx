import { createFileRoute } from "@tanstack/react-router";

import { VoiceEditPreviewScreen } from "~/dictation/voice-edit-preview-screen";

export const Route = createFileRoute("/app/voice-edit-preview")({
  component: VoiceEditPreviewScreen,
});
