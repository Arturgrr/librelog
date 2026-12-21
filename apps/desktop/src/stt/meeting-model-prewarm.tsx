import { useEffect, useRef } from "react";

import { useLanguageModelPrewarm } from "~/ai/hooks/useLLMConnection";
import { useListener } from "~/stt/contexts";

/**
 * Loads the AI model that writes the summary when a meeting starts, and again
 * when it stops: a model on this computer unloads after some minutes idle, so
 * a long meeting would otherwise wait for it once the transcript is final.
 */
export function MeetingModelPrewarm() {
  const status = useListener((state) => state.live.status);
  const prewarm = useLanguageModelPrewarm();
  // The connection changing mid-meeting shouldn't load the model again.
  const prewarmRef = useRef(prewarm);
  prewarmRef.current = prewarm;

  useEffect(() => {
    if (status === "active" || status === "finalizing") {
      prewarmRef.current();
    }
  }, [status]);

  return null;
}
