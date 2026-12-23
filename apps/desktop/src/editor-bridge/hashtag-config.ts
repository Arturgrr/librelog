import { useLingui } from "@lingui/react/macro";
import { useMemo } from "react";

import type { HashtagConfig } from "@anlg/editor/widgets";

import { normalizeTagName } from "~/tags/names";
import { openTag } from "~/tags/open";
import { addSessionTags, loadTagTree } from "~/tags/queries";

const MAX_SUGGESTIONS = 6;

/** Writing `#` in a note finds the tags there are; writing one tags the note. */
export function useHashtagConfig(sessionId: string): HashtagConfig {
  const { t } = useLingui();
  return useMemo(
    () => ({
      handleSearch: async (query) => {
        const wanted = query.trim().toLowerCase();
        return (await loadTagTree())
          .filter(({ path }) => path.includes(wanted))
          .slice(0, MAX_SUGGESTIONS)
          .map(({ path }) => ({ id: path, type: "tag", label: path }));
      },
      onCommit: (written) => {
        const tag = normalizeTagName(written);
        if (!tag) return;
        void addSessionTags(sessionId, [tag]).catch((error) =>
          console.error("[tags] could not tag the note", error),
        );
      },
      onOpen: (written) => {
        const tag = normalizeTagName(written);
        if (tag) openTag(tag);
      },
      hint: t`Use / to make a subtag, like project/checkout.`,
    }),
    [sessionId, t],
  );
}
