import { useRef } from "react";

import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { useChosenLanguageModel } from "~/ai/hooks";
import { useConfigValue } from "~/shared/config";
import { setScreenDescriptionModel } from "~/stt/meeting-screen-descriptions";

/** Gives the screens captured in a meeting the model that describes them. */
export function MeetingScreenDescriber() {
  const enabled = useConfigValue("meeting_screen_descriptions");
  const chosen = useChosenLanguageModel({
    provider: useConfigValue("meeting_screen_descriptions_provider"),
    model: useConfigValue("meeting_screen_descriptions_model"),
  });
  const latest = useRef<ReturnType<typeof useChosenLanguageModel>>(null);
  const privacy = useConfigValue("privacy_mode");
  latest.current = enabled && !privacy ? chosen : null;
  useMountEffect(() => {
    setScreenDescriptionModel(() => latest.current);
    return () => setScreenDescriptionModel(() => null);
  });
  return null;
}
