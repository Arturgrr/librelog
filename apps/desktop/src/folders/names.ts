import { normalizeFolderPath } from "~/session/folders";

/**
 * A path as `#tags` are written and compared: lower case, spaces as `-`. The
 * twin of `folder_key` in `crates/db-app/src/tag_folder_ops.rs`.
 */
export function folderKey(path: string): string {
  return path
    .trim()
    .replace(/^#+/, "")
    .replace(/\\/g, "/")
    .split("/")
    .map((part) => part.trim().replace(/\s+/g, "-").toLowerCase())
    .filter(Boolean)
    .join("/");
}

export function isUnderFolder(path: string, folder: string): boolean {
  return path === folder || path.startsWith(`${folder}/`);
}

/** Whether something in `paths` is in `folder` or in a subfolder of it. */
export function inFolder(
  paths: readonly string[] | undefined,
  folder: string,
): boolean {
  return paths?.some((path) => isUnderFolder(path, folder)) ?? false;
}

/** `path` with `from` at its start turned into `to`; null when that is gone. */
export function movedFolder(
  path: string,
  from: string,
  to: string | null,
): string | null {
  if (!isUnderFolder(path, from)) return path;
  return to === null ? null : `${to}${path.slice(from.length)}`;
}

/** Every path moved, each one once, without the ones that are gone. */
export function movedFolders(
  paths: readonly string[],
  from: string,
  to: string | null,
): string[] {
  return [
    ...new Set(
      paths
        .map((path) => movedFolder(path, from, to))
        .filter((path): path is string => path !== null),
    ),
  ];
}

/**
 * `path` as the folders there are write it: a name that only differs in case
 * is the same folder on most disks.
 */
export function folderAsWritten(
  folders: readonly string[],
  path: string,
): string {
  return path.split("/").reduce((above, name) => {
    const next = above ? `${above}/${name}` : name;
    return folderInTheWay(folders, "", next) ?? next;
  }, "");
}

/** The folder a `#tag` names, however its case and spaces are written. */
export function findFolder(
  folders: readonly string[],
  written: string,
): string | null {
  const path = written.trim().replace(/^#+/, "");
  if (folders.includes(path)) return path;
  const key = folderKey(path);
  return folders.find((folder) => folderKey(folder) === key) ?? null;
}

/**
 * The folder for a `#tag`: the one it names, or the path of a new one inside
 * the folders there are. Null when the name can't be a folder.
 */
export function folderForTag(
  folders: readonly string[],
  tag: string,
): string | null {
  const parts = tag
    .trim()
    .replace(/^#+/, "")
    .split("/")
    .map((part) => part.trim())
    .filter(Boolean);
  for (let end = parts.length; end > 0; end--) {
    const found = findFolder(folders, parts.slice(0, end).join("/"));
    if (found) {
      return normalizeFolderPath([found, ...parts.slice(end)].join("/"));
    }
  }
  return normalizeFolderPath(parts.join("/")) || null;
}

/**
 * The folder already where another would go. A name that only differs in case
 * is the same folder on most disks.
 */
export function folderInTheWay(
  folders: readonly string[],
  from: string,
  to: string,
): string | null {
  if (folders.includes(to)) return to;
  const wanted = to.toLowerCase();
  return (
    folders.find(
      (folder) => folder !== from && folder.toLowerCase() === wanted,
    ) ?? null
  );
}
