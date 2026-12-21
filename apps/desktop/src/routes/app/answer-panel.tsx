import { createFileRoute } from "@tanstack/react-router";

import { AnswerPanelScreen } from "~/dictation/answer-panel-screen";

export const Route = createFileRoute("/app/answer-panel")({
  component: AnswerPanelScreen,
});
