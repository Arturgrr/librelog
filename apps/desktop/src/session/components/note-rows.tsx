import { useLingui } from "@lingui/react/macro";

import { FolderLine } from "~/folders/pill";
import { useDateTimeText } from "~/shared/hooks/useDateTimeText";
import { RowButton, RowCard } from "~/shared/ui/page";
import { sidebarItemFolders } from "~/sidebar/item-fields";
import type { TimelineSessionRow } from "~/sidebar/timeline/utils";
import { useTabs } from "~/store/zustand/tabs";

export type NoteRowsItem = TimelineSessionRow & { id: string };

/** Notes one per row, the newest first, for the pages about a set of them. */
export function NoteRows({ notes }: { notes: NoteRowsItem[] }) {
  const { t } = useLingui();
  const dateText = useDateTimeText();
  const openNew = useTabs((state) => state.openNew);
  const sorted = [...notes].sort((left, right) =>
    String(right.created_at).localeCompare(String(left.created_at)),
  );
  return (
    <RowCard>
      {sorted.map((note) => (
        <RowButton
          key={note.id}
          aside={dateText(note.created_at)}
          onClick={() => openNew({ type: "sessions", id: note.id })}
        >
          <span className="truncate font-medium">
            {note.title || t`Untitled`}
          </span>
          <FolderLine folders={sidebarItemFolders(note)} />
        </RowButton>
      ))}
    </RowCard>
  );
}
