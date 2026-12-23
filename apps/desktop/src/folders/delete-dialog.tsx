import { Trans } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";

import { useFolderSelection } from "./selection";

import { openDestination } from "~/main/nav";
import { deleteNamedFolder } from "~/session/folder-catalog";
import { DestructiveConfirmationDialog } from "~/shared/ui/destructive-confirmation-dialog";
import { useSidebarNotes } from "~/sidebar/note-filter";

export function DeleteFolderDialog({
  path,
  onClose,
}: {
  path: string;
  onClose: () => void;
}) {
  const markFolderDeleted = useFolderSelection(
    (state) => state.markFolderDeleted,
  );
  const remove = useMutation({
    mutationFn: () => deleteNamedFolder(path),
    onSuccess: () => {
      markFolderDeleted(path);
      onClose();
      const { folderFilter } = useSidebarNotes.getState();
      if (folderFilter === path || folderFilter?.startsWith(`${path}/`)) {
        openDestination({ type: "notes" });
      }
    },
  });
  return (
    <DestructiveConfirmationDialog
      open
      onOpenChange={(open) => !open && onClose()}
      title={<Trans>Delete folder</Trans>}
      description={
        <Trans id="Notes stay in All notes. Materials in this folder will be deleted.">
          Notes stay in All notes. This folder, its nested folders, and all
          their materials will be deleted.
        </Trans>
      }
      confirmLabel={<Trans>Delete folder</Trans>}
      isPending={remove.isPending}
      onConfirm={() => remove.mutate()}
    />
  );
}
