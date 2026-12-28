import { useTimelineSessionsTable } from "~/sidebar/timeline/queries";

/** How many notes each folder reaches, its subfolders included. */
export function useFolderNoteCounts(): Map<string, number> {
  const sessions = useTimelineSessionsTable();
  const counts = new Map<string, number>();
  for (const row of Object.values(sessions ?? {})) {
    const parents = new Set<string>();
    for (const path of [row.folder_id ?? "", ...(row.extra_folder_ids ?? [])]) {
      if (!path) continue;
      const parts = path.split("/");
      for (let end = 1; end <= parts.length; end++) {
        parents.add(parts.slice(0, end).join("/"));
      }
    }
    for (const path of parents) counts.set(path, (counts.get(path) ?? 0) + 1);
  }
  return counts;
}
