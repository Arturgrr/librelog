import { useQuery } from "@tanstack/react-query";

import { commands as annotate, type Listed } from "@anlg/plugin-annotate";

import type { DictationEntry } from "./store";

export type AnnotationEntry = Listed;

export type HistoryFilter = "all" | "dictations" | "annotations";

export type UnifiedHistoryItem =
  | { kind: "dictation"; entry: DictationEntry }
  | { kind: "annotation"; entry: AnnotationEntry };

const NO_ANNOTATIONS: AnnotationEntry[] = [];

/**
 * Finished screen annotations, newest first. Annotations live as folders on
 * disk, not in the database, so they are read from the annotate plugin; a
 * platform without it simply has none.
 */
export function useAnnotationHistory(enabled: boolean) {
  const { data } = useQuery({
    queryKey: ["annotate", "list"],
    enabled,
    queryFn: async () => {
      const result = await annotate.list();
      return result.status === "ok" ? result.data : NO_ANNOTATIONS;
    },
  });
  return data ?? NO_ANNOTATIONS;
}

export function annotationMatches(annotation: AnnotationEntry, needle: string) {
  const query = needle.trim().toLowerCase();
  if (!query) return true;
  return `${annotation.narration}\n${annotation.summary}`
    .toLowerCase()
    .includes(query);
}

function timeOf(item: UnifiedHistoryItem) {
  if (item.kind === "annotation") return item.entry.createdAtMs;
  const time = Date.parse(item.entry.createdAt);
  return Number.isNaN(time) ? 0 : time;
}

/**
 * One list, newest first, with pinned dictations kept on top. Dictations are
 * paged; while more remain, annotations older than the last dictation shown
 * wait for the next page, so the list never jumps back in time.
 */
export function mergeHistory({
  dictations,
  annotations,
  hasMoreDictations,
  filter,
  search,
}: {
  dictations: DictationEntry[];
  annotations: AnnotationEntry[];
  hasMoreDictations: boolean;
  filter: HistoryFilter;
  search: string;
}): UnifiedHistoryItem[] {
  const dictationItems: UnifiedHistoryItem[] =
    filter === "annotations"
      ? []
      : dictations.map((entry) => ({ kind: "dictation", entry }));
  const annotationItems: UnifiedHistoryItem[] =
    filter === "dictations"
      ? []
      : annotations
          .filter((annotation) => annotationMatches(annotation, search))
          .map((entry) => ({ kind: "annotation", entry }));

  const pinned = dictationItems.filter(
    (item) => item.kind === "dictation" && item.entry.pinned,
  );
  const timeline = dictationItems.filter(
    (item) => item.kind === "dictation" && !item.entry.pinned,
  );
  const oldestShown =
    hasMoreDictations && timeline.length > 0
      ? Math.min(...timeline.map(timeOf))
      : -Infinity;
  const visibleAnnotations = annotationItems.filter(
    (item) => timeOf(item) >= oldestShown,
  );

  return [
    ...pinned,
    ...[...timeline, ...visibleAnnotations].sort(
      (a, b) => timeOf(b) - timeOf(a),
    ),
  ];
}
