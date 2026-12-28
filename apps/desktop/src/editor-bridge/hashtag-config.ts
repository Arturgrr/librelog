import { useLingui } from "@lingui/react/macro";
import { useMemo } from "react";

import type { HashtagConfig } from "@anlg/editor/widgets";
import { toast } from "@anlg/ui/components/ui/toast";

import { fileSessionByTags } from "~/folders/membership";
import { folderKey } from "~/folders/names";
import { openFolderByTag } from "~/folders/open";
import { loadFolderPaths } from "~/session/queries/folders";

const MAX_SUGGESTIONS = 6;

/** Writing `#` in a note finds the folders; writing one puts the note there. */
export function useHashtagConfig(sessionId: string): HashtagConfig {
  const { t } = useLingui();
  return useMemo(
    () => ({
      handleSearch: async (query) => {
        const wanted = folderKey(query);
        return (await loadFolderPaths())
          .map((path) => ({ id: path, type: "tag", label: folderKey(path) }))
          .filter(({ label }) => label.includes(wanted))
          .slice(0, MAX_SUGGESTIONS);
      },
      onCommit: (written) => {
        void fileSessionByTags(sessionId, [written]).catch((error) => {
          console.error("[folders] could not file the note", error);
          toast.error(t`Could not put the note in the folder.`);
        });
      },
      onOpen: (written) =>
        void openFolderByTag(written, t`This folder no longer exists.`),
      hint: t`Puts the note in the folder. Use / for a subfolder, like project/checkout.`,
    }),
    [sessionId, t],
  );
}
