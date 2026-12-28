import {
  commands as windowsCommands,
  getCurrentWebviewWindowLabel,
} from "@anlg/plugin-windows";
import { toast } from "@anlg/ui/components/ui/toast";

import { findFolder } from "./names";

import { openFolder } from "~/main/nav";
import { loadFolderPaths } from "~/session/queries/folders";
import { foldersNavigationEvent } from "~/shared/folders-navigation";

/** Opens the folder's page, which only the main window has. */
export async function openFolderInMain(path: string): Promise<void> {
  if (getCurrentWebviewWindowLabel() === "main") {
    openFolder(path);
    return;
  }
  const shown = await windowsCommands.windowShow({ type: "main" });
  const result =
    shown.status === "error"
      ? shown
      : await windowsCommands.windowEmitNavigate(
          { type: "main" },
          foldersNavigationEvent(path),
        );
  if (result.status === "error") {
    console.error("[folders] could not open the folder", result.error);
  }
}

/** Opens the folder a `#tag` names; one no longer there says `missing`. */
export async function openFolderByTag(
  tag: string,
  missing: string,
): Promise<void> {
  const path = findFolder(await loadFolderPaths(), tag);
  if (path) await openFolderInMain(path);
  else toast.info(missing);
}
