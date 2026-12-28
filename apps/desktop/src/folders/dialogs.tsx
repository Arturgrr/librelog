import { Plural, Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";

import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@anlg/ui/components/ui/dialog";
import { toast } from "@anlg/ui/components/ui/toast";

import { deleteFolder, moveFolder } from "./change";
import {
  useFolderDialog,
  useRequestFolderMove,
  requestFolderMove,
} from "./dialog-state";
import { folderDropTarget } from "./drag";
import { EditFolderDialog } from "./edit-dialog";
import { useFolderNoteCounts } from "./note-counts";
import { FolderList } from "./picker";

import { openFolder } from "~/main/nav";
import { createNamedFolder } from "~/session/folder-catalog";
import { folderDisplayName } from "~/session/folders";
import { useFolderPaths } from "~/session/queries/folders";
import { DestructiveConfirmationDialog } from "~/shared/ui/destructive-confirmation-dialog";
import { FolderNameDialog } from "~/sidebar/folder-name-dialog";

export function FolderDialogs() {
  const { t } = useLingui();
  const dialog = useFolderDialog((state) => state.dialog);
  const show = useFolderDialog((state) => state.show);
  const close = () => show(null);
  switch (dialog?.kind) {
    case "create": {
      const { parent } = dialog;
      return (
        <FolderNameDialog
          open
          title={
            parent
              ? t`New folder in ${folderDisplayName(parent)}`
              : t`New folder`
          }
          confirmLabel={t`Create`}
          onOpenChange={close}
          onSubmit={async (name) => {
            openFolder(
              await createNamedFolder(parent ? `${parent}/${name}` : name),
            );
          }}
        />
      );
    }
    case "rename": {
      const { path } = dialog;
      return (
        <FolderNameDialog
          open
          title={t`Rename folder`}
          confirmLabel={t`Rename`}
          initialValue={folderDisplayName(path)}
          // The question about joining two folders takes this one's place.
          onOpenChange={() =>
            useFolderDialog.getState().dialog === dialog && close()
          }
          onSubmit={async (name) => {
            const to = `${path.slice(0, path.lastIndexOf("/") + 1)}${name}`;
            if (to !== path) await requestFolderMove(path, to);
          }}
        />
      );
    }
    case "edit":
      return <EditFolderDialog path={dialog.path} onClose={close} />;
    case "move":
      return <MoveFolderDialog path={dialog.path} onClose={close} />;
    case "join":
      return (
        <JoinFoldersDialog from={dialog.from} to={dialog.to} onClose={close} />
      );
    case "delete":
      return <DeleteFolderDialog path={dialog.path} onClose={close} />;
    default:
      return null;
  }
}

function MoveFolderDialog({
  path,
  onClose,
}: {
  path: string;
  onClose: () => void;
}) {
  const { t } = useLingui();
  const move = useRequestFolderMove();
  const parent = path.slice(0, Math.max(path.lastIndexOf("/"), 0));
  const moveTo = (destination: string) => {
    onClose();
    const to = folderDropTarget(path, destination);
    if (to) move.mutate({ from: path, to });
  };
  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent className="sm:max-w-sm">
        <DialogHeader className="pr-6">
          <DialogTitle>
            <Trans>Move “{folderDisplayName(path)}” to</Trans>
          </DialogTitle>
          <DialogDescription>
            <Trans>Its subfolders and everything in them go along.</Trans>
          </DialogDescription>
        </DialogHeader>
        <FolderList
          selected={parent ? [parent] : []}
          without={path}
          first={{
            label: t`Top level`,
            selected: !parent,
            onPick: () => moveTo(""),
          }}
          onPick={moveTo}
        />
      </DialogContent>
    </Dialog>
  );
}

function JoinFoldersDialog({
  from,
  to,
  onClose,
}: {
  from: string;
  to: string;
  onClose: () => void;
}) {
  const { t } = useLingui();
  const join = useMutation({
    mutationFn: () => moveFolder(from, to, { merge: true }),
    onSuccess: onClose,
    onError: () => toast.error(t`Could not join the folders.`),
  });
  return (
    <DestructiveConfirmationDialog
      open
      onOpenChange={(open) => !open && onClose()}
      title={<Trans>There is already a folder “{to}”</Trans>}
      description={
        <Trans>
          Join the two? Notes, tasks, materials and subfolders of “{from}” go to
          it.
        </Trans>
      }
      confirmLabel={<Trans context="folders">Join</Trans>}
      confirmVariant="default"
      isPending={join.isPending}
      onConfirm={() => join.mutate()}
    />
  );
}

function DeleteFolderDialog({
  path,
  onClose,
}: {
  path: string;
  onClose: () => void;
}) {
  const { t } = useLingui();
  const notes = useFolderNoteCounts().get(path) ?? 0;
  const subfolders = useFolderPaths().filter((folder) =>
    folder.startsWith(`${path}/`),
  ).length;
  const remove = useMutation({
    mutationFn: () => deleteFolder(path),
    onSuccess: onClose,
    onError: () => toast.error(t`Could not delete the folder.`),
  });
  return (
    <DestructiveConfirmationDialog
      open
      onOpenChange={(open) => !open && onClose()}
      title={<Trans>Delete “{folderDisplayName(path)}”?</Trans>}
      description={
        <>
          {notes ? (
            <Plural
              value={notes}
              one="# note leaves the folder and stays in Librelog."
              other="# notes leave the folder and stay in Librelog."
            />
          ) : (
            <Trans>No note is deleted.</Trans>
          )}{" "}
          <Trans>Tasks stay too.</Trans>{" "}
          {subfolders ? (
            <Plural
              value={subfolders}
              one="The folder, its # subfolder and their materials are deleted."
              other="The folder, its # subfolders and their materials are deleted."
            />
          ) : (
            <Trans>The folder and its materials are deleted.</Trans>
          )}
        </>
      }
      confirmLabel={<Trans>Delete folder</Trans>}
      isPending={remove.isPending}
      onConfirm={() => remove.mutate()}
    />
  );
}
