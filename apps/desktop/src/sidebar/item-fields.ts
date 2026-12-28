import { normalizeFolderPath } from "~/session/folders";

export function parseFolderList(value: string | null | undefined): string[] {
  if (!value) {
    return [];
  }

  try {
    const parsed = JSON.parse(value);
    if (!Array.isArray(parsed)) {
      return [];
    }

    const names = new Set<string>();
    for (const entry of parsed) {
      if (typeof entry !== "string") {
        continue;
      }
      const name = entry.trim();
      if (name) {
        names.add(name);
      }
    }

    return [...names].sort((left, right) => left.localeCompare(right));
  } catch {
    return [];
  }
}

/** The folders a note's row shows, its main one first. */
export function sidebarItemFolders({
  folder_id,
  extra_folder_ids = [],
}: {
  folder_id?: string | null;
  extra_folder_ids?: string[];
}): string[] {
  return [normalizeFolderPath(folder_id ?? ""), ...extra_folder_ids].filter(
    (path): path is string => Boolean(path),
  );
}
