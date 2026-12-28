import { useLingui } from "@lingui/react/macro";

import { FolderSimple, X } from "@anlg/ui/components/icons";
import { focusRingClassName } from "@anlg/ui/lib/focus-ring";
import { cn } from "@anlg/utils";

import { isUnderFolder } from "./names";

import { folderDisplayName } from "~/session/folders";

/**
 * Turns a folder of the filter on or off. One stands for its subfolders, so
 * those leave the list when it comes in.
 */
export function toggleFolderFilter(
  folders: readonly string[],
  path: string,
): string[] {
  return folders.includes(path)
    ? folders.filter((folder) => folder !== path)
    : [...folders.filter((folder) => !isUnderFolder(folder, path)), path];
}

/** The folders a list is filtered by, each with a way to clear it. */
export function FolderFilterChips({
  folders,
  onChange,
}: {
  folders: readonly string[];
  onChange: (folders: string[]) => void;
}) {
  const { t } = useLingui();
  return folders.map((path) => (
    <span
      key={path}
      title={path}
      className="bg-foreground text-card inline-flex h-6 max-w-full min-w-0 items-center gap-1 rounded-sm pl-1.5 text-xs"
    >
      <FolderSimple size={12} className="shrink-0" aria-hidden />
      <span className="truncate">{folderDisplayName(path)}</span>
      <button
        type="button"
        aria-label={t`Stop filtering by ${path}`}
        onClick={() => onChange(folders.filter((folder) => folder !== path))}
        className={cn([
          "flex size-6 shrink-0 items-center justify-center rounded-sm",
          focusRingClassName,
        ])}
      >
        <X size={11} />
      </button>
    </span>
  ));
}
