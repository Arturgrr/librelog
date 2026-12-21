import { createFileRoute } from "@tanstack/react-router";

import { ScratchpadScreen } from "~/scratchpad/screen";

export const Route = createFileRoute("/app/scratchpad")({
  component: ScratchpadScreen,
});
