import { useQuery } from "@tanstack/react-query";

import { scanWatchedFolder } from "@anlg/plugin-db";

import { useConfigValues } from "~/shared/config";

const SCAN_INTERVAL_MS = 15_000;

export function parseWatchedExtensions(value: string): string[] {
  return value
    .split(/[\s,]+/)
    .map((extension) => extension.trim().replace(/^\./, "").toLowerCase())
    .filter(Boolean);
}

export function watchedFolderQueryKey(
  folder: string,
  extensions: string,
  destination: string,
) {
  return ["watched-folder", folder, extensions, destination] as const;
}

/**
 * Imports audio that lands in the watched folder, the way `librelog meetings
 * import` does; the recording import worker then transcribes and summarizes
 * it into a note.
 */
export function WatchedFolderWorker() {
  const {
    watched_folder_enabled: enabled,
    watched_folder_path: folder,
    watched_folder_extensions: extensions,
    watched_folder_destination: destination,
  } = useConfigValues([
    "watched_folder_enabled",
    "watched_folder_path",
    "watched_folder_extensions",
    "watched_folder_destination",
  ] as const);
  useQuery({
    queryKey: watchedFolderQueryKey(folder, extensions, destination),
    queryFn: () =>
      scanWatchedFolder({
        folder,
        extensions: parseWatchedExtensions(extensions),
        folderPath: destination || null,
      }),
    enabled: enabled && folder.trim() !== "",
    refetchInterval: SCAN_INTERVAL_MS,
    refetchIntervalInBackground: true,
    retry: false,
  });
  return null;
}
