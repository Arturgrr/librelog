import { useQuery, useQueryClient } from "@tanstack/react-query";
import { listen } from "@tauri-apps/api/event";
import { useState } from "react";

import { commands as annotate, type Listed } from "@anlg/plugin-annotate";
import {
  commands as capture,
  events as captureEvents,
  type CaptureEntry,
} from "@anlg/plugin-capture";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { CAPTURE_EDITED_EVENT } from "./editor-window";
import { unwrap } from "./lifecycle";
import { captureAvailable } from "./system";

import { annotateAvailable } from "~/annotate/system";

export const CAPTURES_QUERY_KEY = ["captures"];

/** A picture, video or annotation of the screen, whichever plugin keeps it. */
export type CaptureLibraryItem =
  | { kind: "annotation"; id: string; time: number; annotation: Listed }
  | { kind: "capture"; id: string; time: number; capture: CaptureEntry };

export function mergeCaptures(
  captures: readonly CaptureEntry[],
  annotations: readonly Listed[],
): CaptureLibraryItem[] {
  return [
    ...captures.map((entry) => ({
      kind: "capture" as const,
      id: entry.id,
      time: entry.createdMs,
      capture: entry,
    })),
    ...annotations.map((annotation) => ({
      kind: "annotation" as const,
      id: annotation.id,
      time: annotation.createdAtMs,
      annotation,
    })),
  ].sort((left, right) => right.time - left.time);
}

export function useCaptureLibrary() {
  const client = useQueryClient();
  // Bumped whenever a file may have been rewritten in place, so pictures
  // with an unchanged path are fetched again.
  const [version, setVersion] = useState(0);
  const captures = useQuery({
    queryKey: CAPTURES_QUERY_KEY,
    enabled: captureAvailable(),
    queryFn: async () => unwrap(await capture.listCaptures()),
    refetchOnWindowFocus: true,
  });
  // Annotations are folders on disk; a platform without them has none.
  const annotations = useQuery({
    queryKey: ["annotate", "list"],
    enabled: annotateAvailable(),
    queryFn: async () => {
      const result = await annotate.list();
      return result.status === "ok" ? result.data : [];
    },
    refetchOnWindowFocus: true,
  });

  useMountEffect(() => {
    if (!captureAvailable()) return;
    let disposed = false;
    const stops: (() => void)[] = [];
    const keep = (stop: () => void) => (disposed ? stop() : stops.push(stop));
    const refresh = () => {
      setVersion((current) => current + 1);
      void client.invalidateQueries({ queryKey: CAPTURES_QUERY_KEY });
    };
    void captureEvents.captureEvent
      .listen(({ payload }) => {
        if (payload.type === "captured") refresh();
      })
      .then(keep);
    void listen(CAPTURE_EDITED_EVENT, refresh).then(keep);
    return () => {
      disposed = true;
      for (const stop of stops) stop();
    };
  });

  return {
    items: mergeCaptures(captures.data ?? [], annotations.data ?? []),
    version,
    error: captures.error,
    isLoading: captures.isLoading || annotations.isLoading,
  };
}
