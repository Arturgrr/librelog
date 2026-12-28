import { useCollapsedFolders } from "./collapsed";
import { findFolder, isUnderFolder, movedFolder, movedFolders } from "./names";
import { useFolderSelection } from "./selection";

import { renameWorkflowFolders } from "~/automations/workflows";
import { followFolderInScope, updateQuestionScope } from "~/chat/scope/scope";
import { openDestination } from "~/main/nav";
import { deleteNamedFolder, renameNamedFolder } from "~/session/folder-catalog";
import { loadFolderPaths } from "~/session/queries/folders";
import { getStoredSettingValues, setSettingValue } from "~/settings/queries";
import { useSidebarNotes } from "~/sidebar/note-filter";
import { useTabs } from "~/store/zustand/tabs";
import { useTasksView } from "~/tasks/view";

/** Moves or renames a folder, or joins it with the one at `to`. */
export async function moveFolder(
  from: string,
  to: string,
  { merge = false } = {},
): Promise<void> {
  const folders = await loadFolderPaths();
  await renameNamedFolder(from, to, { merge });
  await followFolder(folders, from, to);
}

/** Deletes a folder and its subfolders; what is in them only leaves them. */
export async function deleteFolder(path: string): Promise<void> {
  const folders = await loadFolderPaths();
  await deleteNamedFolder(path);
  await followFolder(folders, path, null);
}

/**
 * What the screens, the settings and the automations say of a folder that
 * changed. `folders` are the ones there were before.
 */
async function followFolder(
  folders: string[],
  from: string,
  to: string | null,
) {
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
  updateQuestionScope((scope) => followFolderInScope(scope, from, to));
  if (
    to === null &&
    inFolder &&
    useTabs.getState().currentTab?.type === "folders"
  ) {
    openDestination({ type: "notes" });
  }
  const { watched_folder_destination: destination } = (
    await getStoredSettingValues()
  ).values;
  if (destination && isUnderFolder(destination, from)) {
    await setSettingValue(
      "watched_folder_destination",
      movedFolder(destination, from, to) ?? "",
    );
  }
  await renameWorkflowFolders((path) => {
    // An automation from before kept the folder's name as a tag.
    const folder = findFolder(folders, path) ?? path;
    return isUnderFolder(folder, from) ? movedFolder(folder, from, to) : path;
  });
}
