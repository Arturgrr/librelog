import { useCollapsedFolders } from "./collapsed";
import { folderKey, isUnderFolder, movedFolder, movedFolders } from "./names";
import { useFolderSelection } from "./selection";

import { renameWorkflowFolders } from "~/automations/workflows";
import { updateQuestionScope } from "~/chat/scope/scope";
import { openDestination } from "~/main/nav";
import { deleteNamedFolder, renameNamedFolder } from "~/session/folder-catalog";
import { useSidebarNotes } from "~/sidebar/note-filter";
import { useTabs } from "~/store/zustand/tabs";
import { useTasksView } from "~/tasks/view";

/** Moves or renames a folder, or joins it with the one at `to`. */
export async function moveFolder(
  from: string,
  to: string,
  { merge = false } = {},
): Promise<void> {
  await renameNamedFolder(from, to, { merge });
  await followFolder(from, to);
}

/** Deletes a folder and its subfolders; what is in them only leaves them. */
export async function deleteFolder(path: string): Promise<void> {
  await deleteNamedFolder(path);
  await followFolder(path, null);
}

/** What the screens and the automations say of a folder that changed. */
async function followFolder(from: string, to: string | null) {
  const { folderFilter } = useSidebarNotes.getState();
  const inFolder = folderFilter !== null && isUnderFolder(folderFilter, from);
  useFolderSelection.getState().followFolder(from, to);
  useCollapsedFolders.getState().follow(from, to);
  useSidebarNotes.setState((state) => ({
    folderFilter:
      state.folderFilter && movedFolder(state.folderFilter, from, to),
    folders: movedFolders(state.folders, from, to),
  }));
  useTasksView.setState((state) => ({
    folders: movedFolders(state.folders, from, to),
  }));
  updateQuestionScope((scope) => ({
    ...scope,
    folders: movedFolders(scope.folders, from, to),
  }));
  if (
    to === null &&
    inFolder &&
    useTabs.getState().currentTab?.type === "folders"
  ) {
    openDestination({ type: "notes" });
  }
  // An automation from before kept the folder's name as a tag.
  await renameWorkflowFolders((path) =>
    isUnderFolder(folderKey(path), folderKey(from))
      ? to && `${to}${path.slice(from.length)}`
      : path,
  );
}
