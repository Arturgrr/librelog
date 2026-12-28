import { useLingui } from "@lingui/react/macro";
import type { ReactNode } from "react";

import { Camera } from "@anlg/ui/components/icons";

import { useItemFolders } from "./membership";
import { inFolder } from "./names";
import { FolderLine } from "./pill";

import { useCaptureLibrary } from "~/capture/library";
import { useDictationsByIds } from "~/dictation/history/queries";
import { useDateTimeText } from "~/shared/hooks/useDateTimeText";
import { EmptyState, RowButton, RowCard } from "~/shared/ui/page";
import { useCaptureText } from "~/sidebar/captures";
import { useLibrarySelection } from "~/sidebar/library-selection";
import { useTabs } from "~/store/zustand/tabs";

/** The captures and dictations in a folder or its subfolders. */
export function FiledItems({ path }: { path: string }) {
  const { t } = useLingui();
  const openNew = useTabs((state) => state.openNew);
  const dateText = useDateTimeText();
  const describe = useCaptureText();
  const captureFolders = useItemFolders("capture");
  const dictationFolders = useItemFolders("dictation");
  const captures = useCaptureLibrary().items;
  const dictations = useDictationsByIds(
    [...dictationFolders]
      .filter(([, folders]) => inFolder(folders, path))
      .map(([id]) => id),
  );
  const rows: {
    id: string;
    title: string;
    type: ReactNode;
    time: number;
    folders: string[];
    open: () => void;
  }[] = [
    ...captures
      .filter((item) => inFolder(captureFolders.get(item.id), path))
      .map((item) => ({
        id: item.id,
        ...describe(item),
        time: item.time,
        folders: captureFolders.get(item.id) ?? [],
        open: () => {
          useLibrarySelection.setState({ captureId: item.id });
          openNew({ type: "captures" });
        },
      })),
    ...dictations.map((entry) => ({
      id: entry.id,
      title: entry.finalText || entry.rawText,
      type: t`Dictation`,
      time: Date.parse(entry.createdAt),
      folders: dictationFolders.get(entry.id) ?? [],
      open: () => {
        useLibrarySelection.setState({ dictationId: entry.id });
        openNew({ type: "dictations" });
      },
    })),
  ].sort((left, right) => right.time - left.time);

  if (rows.length === 0) {
    return (
      <EmptyState
        icon={Camera}
        title={t`No capture or dictation in this folder`}
      />
    );
  }
  return (
    <RowCard>
      {rows.map((row) => (
        <RowButton
          key={row.id}
          onClick={row.open}
          aside={
            <>
              {row.type}, {dateText(row.time)}
            </>
          }
        >
          <span className="truncate font-medium">{row.title}</span>
          <FolderLine
            folders={row.folders.filter((folder) => folder !== path)}
          />
        </RowButton>
      ))}
    </RowCard>
  );
}
