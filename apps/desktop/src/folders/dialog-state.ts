import { useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { create } from "zustand";

import { toast } from "@anlg/ui/components/ui/toast";

import { moveFolder } from "./change";
import { folderInTheWay } from "./names";

import { loadFolderPaths } from "~/session/queries/folders";

type FolderDialogState =
  | { kind: "create"; parent: string }
  | { kind: "edit" | "rename" | "move" | "delete"; path: string }
  | { kind: "join"; from: string; to: string };

export const useFolderDialog = create<{
  dialog: FolderDialogState | null;
  show: (dialog: FolderDialogState | null) => void;
}>((set) => ({ dialog: null, show: (dialog) => set({ dialog }) }));

/**
 * Moves or renames a folder, or asks first when that would join it with
 * another. True when it is done.
 */
export async function requestFolderMove(
  from: string,
  to: string,
): Promise<boolean> {
  const existing = folderInTheWay(await loadFolderPaths(), from, to);
  if (existing) {
    useFolderDialog.getState().show({ kind: "join", from, to: existing });
    return false;
  }
  await moveFolder(from, to);
  return true;
}

/** Moving a folder by dragging it or by picking where it goes. */
export function useRequestFolderMove() {
  const { t } = useLingui();
  return useMutation({
    mutationFn: ({ from, to }: { from: string; to: string }) =>
      requestFolderMove(from, to),
    onError: () => toast.error(t`Could not move the folder.`),
  });
}
