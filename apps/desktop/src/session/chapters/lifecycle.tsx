import { useEffect, useRef } from "react";

import { LiveChaptersService } from "./live";
import { loadSessionChapters, saveSessionChapters } from "./storage";
import { loadChapterTranscript } from "./transcript";

import { loadNoteLanguageModel, useOwnLLMConnection } from "~/ai/hooks";
import { useConfigValues } from "~/shared/config";
import { listenerStore } from "~/store/zustand/listener/instance";
import { parseDictionaryTermsJson } from "~/stt/keywords";

export function LiveChaptersLifecycle() {
  // Null while AI is turned off or no language model is configured.
  const { conn } = useOwnLLMConnection();
  const { meeting_live_chapters, personalization_dictionary_terms } =
    useConfigValues([
      "meeting_live_chapters",
      "personalization_dictionary_terms",
    ] as const);

  const latest = useRef({
    conn,
    enabled: meeting_live_chapters,
    terms: personalization_dictionary_terms,
  });
  latest.current = {
    conn,
    enabled: meeting_live_chapters,
    terms: personalization_dictionary_terms,
  };

  useEffect(() => {
    const service = new LiveChaptersService({
      subscribe: (listener) =>
        listenerStore.subscribe((state) => listener(state.live)),
      getLive: () => listenerStore.getState().live,
      isEnabled: () => latest.current.enabled,
      getModel: (sessionId, live) =>
        // Nothing of a company's note leaves while it is being recorded.
        loadNoteLanguageModel(sessionId, latest.current.conn, {
          ownOnly: live,
        }),
      getTerms: () => parseDictionaryTermsJson(latest.current.terms),
      loadTranscript: loadChapterTranscript,
      load: loadSessionChapters,
      save: saveSessionChapters,
    });
    service.start();
    return () => service.dispose();
  }, []);

  return null;
}
