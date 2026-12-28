import type { DragEvent } from "react";
import { create } from "zustand";

import { isUnderFolder } from "./names";

const DRAG_TYPE = "application/x-librelog-folder";

/** The folder being dragged: while it is over a place, only its type shows. */
export const useFolderDrag = create<{ path: string | null }>(() => ({
  path: null,
}));

export function startFolderDrag(event: DragEvent, path: string) {
  event.dataTransfer.setData(DRAG_TYPE, path);
  event.dataTransfer.setData("text/plain", path);
  event.dataTransfer.effectAllowed = "move";
  useFolderDrag.setState({ path });
}

export function endFolderDrag() {
  useFolderDrag.setState({ path: null });
}

/**
 * Where the dragged folder would go when dropped on `parent`, or on the top
 * level when that is "". Null when it can't go there or already is.
 */
export function folderDropTarget(
  dragged: string | null,
  parent: string,
): string | null {
  if (!dragged || (parent && isUnderFolder(parent, dragged))) return null;
  const name = dragged.slice(dragged.lastIndexOf("/") + 1);
  const target = parent ? `${parent}/${name}` : name;
  return target === dragged ? null : target;
}
