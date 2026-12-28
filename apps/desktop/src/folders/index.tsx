import { Plural, Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { useRef, useState } from "react";

import {
  ChatCircle,
  DotsThree,
  File,
  FolderSimple,
  NotePencil,
  PencilSimple,
  Plus,
  Trash,
  X,
} from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@anlg/ui/components/ui/dropdown-menu";
import { toast } from "@anlg/ui/components/ui/toast";
import { focusRingClassName } from "@anlg/ui/lib/focus-ring";
import { cn } from "@anlg/utils";

import { useFolderDialog } from "./dialog-state";
import { FiledItems } from "./filed-items";
import { inFolder } from "./names";
import { useFolderNoteCounts } from "./note-counts";
import { useActiveFolderPath, useFolderSelection } from "./selection";

import { useAskAboutFolder } from "~/chat/scope/ask";
import { openFolder } from "~/main/nav";
import { NoteRows } from "~/session/components/note-rows";
import {
  deleteLocalFolderMaterial,
  diskAttachmentId,
  type FolderMaterialRecord,
  useFolderMaterials,
} from "~/session/folder-attachments";
import { resolvedFolderIcon } from "~/session/folder-icon";
import { FolderInstructionsField } from "~/session/folder-instructions";
import { folderDisplayName } from "~/session/folders";
import { useFolderIcons, useFolderPaths } from "~/session/queries";
import { useFolderMaterialUpload } from "~/shared/hooks/useFileUpload";
import { StandardContentWrapper } from "~/shared/main";
import { useLocalUserId } from "~/shared/owner-user";
import { IconButton } from "~/shared/ui/icon-button";
import {
  Breadcrumb,
  EmptyState,
  Page,
  PageHeader,
  RowCard,
  TileButton,
} from "~/shared/ui/page";
import { Segments } from "~/shared/ui/segments";
import { useNewNote } from "~/shared/useNewNote";
import { useTimelineSessionsTable } from "~/sidebar/timeline/queries";
import { filterTimelineSessionsByFolder } from "~/sidebar/timeline/utils";
import { AddTaskForm } from "~/tasks/add-form";
import { actionItemFolders, useActionItems } from "~/tasks/queries";
import { TaskRow } from "~/tasks/task-row";
import { TemplateIconGlyph } from "~/templates/template-icon";

export function TabContentFolders() {
  const folders = useFolderPaths();
  const activeFolder = useActiveFolderPath(folders);

  if (!activeFolder) {
    return (
      <StandardContentWrapper>
        <p className="text-muted-foreground flex h-full items-center justify-center px-6 text-sm">
          <Trans>
            No folders yet. Create one to group notes and materials.
          </Trans>
        </p>
      </StandardContentWrapper>
    );
  }

  return (
    <FolderPage key={activeFolder} path={activeFolder} folders={folders} />
  );
}

function FolderPage({ path, folders }: { path: string; folders: string[] }) {
  const { t } = useLingui();
  const [content, setContent] = useState<
    "notes" | "tasks" | "items" | "materials" | "context"
  >("notes");
  const showDialog = useFolderDialog((state) => state.show);
  const ask = useAskAboutFolder();
  const icons = useFolderIcons();
  const iconOverrides = useFolderSelection((state) => state.iconOverrides);
  const counts = useFolderNoteCounts();
  const newNote = useNewNote();
  const selfHumanId = useLocalUserId();
  const notes = Object.entries(
    filterTimelineSessionsByFolder(useTimelineSessionsTable(), path) ?? {},
  ).map(([id, note]) => ({ id, ...note }));
  const tasks = useActionItems().filter(
    (item) => !item.done && inFolder(actionItemFolders(item), path),
  );
  const subfolders = folders.filter(
    (folder) =>
      folder.startsWith(`${path}/`) &&
      !folder.slice(path.length + 1).includes("/"),
  );
  const parents = path.split("/").slice(0, -1);
  const glyph = (folder: string, className: string) => (
    <TemplateIconGlyph
      icon={resolvedFolderIcon(folder, icons, iconOverrides)}
      className={className}
    />
  );

  return (
    <Page>
      <div className="flex flex-col gap-3">
        {parents.length ? (
          <Breadcrumb
            items={parents.map((label, index) => ({
              label,
              onClick: () => openFolder(parents.slice(0, index + 1).join("/")),
            }))}
          />
        ) : null}
        <PageHeader
          mark={glyph(path, "size-5 text-lg")}
          title={folderDisplayName(path)}
        >
          <Button variant="outline" onClick={() => ask(path)}>
            <ChatCircle size={14} />
            <Trans>Ask about the folder</Trans>
          </Button>
          <Button variant="outline" onClick={newNote}>
            <NotePencil size={14} />
            <Trans>New note here</Trans>
          </Button>
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <button
                type="button"
                aria-label={t`Folder actions`}
                className={cn([
                  "text-icon-muted hover:bg-hover hover:text-icon flex size-7 items-center justify-center rounded-md",
                  focusRingClassName,
                ])}
              >
                <DotsThree size={16} />
              </button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end">
              <DropdownMenuItem
                onSelect={() => showDialog({ kind: "edit", path })}
              >
                <PencilSimple size={14} />
                <Trans>Edit folder</Trans>
              </DropdownMenuItem>
              <DropdownMenuItem
                onSelect={() => showDialog({ kind: "create", parent: path })}
              >
                <Plus size={14} />
                <Trans>New subfolder</Trans>
              </DropdownMenuItem>
              <DropdownMenuItem
                onSelect={() => showDialog({ kind: "move", path })}
              >
                <FolderSimple size={14} />
                <Trans>Move folder</Trans>
              </DropdownMenuItem>
              <DropdownMenuItem
                onSelect={() => showDialog({ kind: "delete", path })}
              >
                <Trash size={14} />
                <Trans>Delete folder</Trans>
              </DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
        </PageHeader>
      </div>
      {subfolders.length ? (
        <div className="grid gap-2 @lg:grid-cols-2 @2xl:grid-cols-3">
          {subfolders.map((folder) => (
            <TileButton
              key={folder}
              icon={glyph(folder, "size-[18px] text-base")}
              title={folderDisplayName(folder)}
              detail={
                <Plural
                  value={counts.get(folder) ?? 0}
                  one="# note"
                  other="# notes"
                />
              }
              onClick={() => openFolder(folder)}
            />
          ))}
        </div>
      ) : null}
      <Segments
        label={t`What is in the folder`}
        items={[
          { value: "notes", label: t`Notes` },
          { value: "tasks", label: t`Tasks` },
          { value: "items", label: t`Captures and dictations` },
          { value: "materials", label: t`Materials` },
          { value: "context", label: t`Context` },
        ]}
        value={content}
        onChange={setContent}
      />
      {content === "notes" ? (
        notes.length ? (
          <NoteRows notes={notes} />
        ) : (
          <EmptyState
            icon={FolderSimple}
            title={t`This folder is empty`}
            description={t`Drag notes to it in the sidebar, or create one here.`}
          />
        )
      ) : content === "tasks" ? (
        <div className="flex flex-col gap-4">
          <AddTaskForm selfHumanId={selfHumanId} folder={path} />
          {tasks.length ? (
            <ul className="-mx-2">
              {tasks.map((item) => (
                <TaskRow
                  key={item.id}
                  item={item}
                  selfHumanId={selfHumanId}
                  showFolder={actionItemFolders(item).some(
                    (folder) => folder !== path,
                  )}
                />
              ))}
            </ul>
          ) : (
            <p className="text-muted-foreground py-8 text-center text-sm">
              <Trans>No open task in this folder.</Trans>
            </p>
          )}
        </div>
      ) : content === "items" ? (
        <FiledItems path={path} />
      ) : content === "materials" ? (
        <FolderMaterials path={path} />
      ) : (
        <div className="flex flex-col gap-2">
          <span className="text-sm font-medium">
            <Trans>What these notes are usually about</Trans>
          </span>
          <span className="text-muted-foreground text-xs">
            <Trans>
              The AI reads this when it summarizes the folder's notes.
            </Trans>
          </span>
          <FolderInstructionsField folderPath={path} rows={4} />
        </div>
      )}
    </Page>
  );
}

function FolderMaterials({ path }: { path: string }) {
  const { t } = useLingui();
  const materials = useFolderMaterials(path);
  const uploadMaterial = useFolderMaterialUpload(path);
  const inputRef = useRef<HTMLInputElement>(null);
  const upload = useMutation({
    mutationFn: uploadMaterial,
    onError: () => toast.error(t`Could not add the file.`),
  });
  const remove = useMutation({
    mutationFn: (material: FolderMaterialRecord) =>
      deleteLocalFolderMaterial({
        folderPath: path,
        attachmentId: diskAttachmentId(material.relativePath),
      }),
    onError: () => toast.error(t`Could not remove the file.`),
  });
  const busy = upload.isPending || remove.isPending;

  return (
    <div className="flex flex-col items-start gap-3">
      <p className="text-muted-foreground text-xs">
        <Trans>
          The AI consults these files when it summarizes the folder's notes.
        </Trans>
      </p>
      {materials.length ? (
        <RowCard className="w-full">
          {materials.map((material) => (
            <div
              key={material.id}
              className="flex items-center gap-2.5 py-1.5 pr-2 pl-3.5 text-sm"
            >
              <File
                size={16}
                className="text-icon-muted shrink-0"
                aria-hidden
              />
              <span
                className="min-w-0 flex-1 truncate"
                title={material.filename}
              >
                {material.filename}
              </span>
              <IconButton
                label={t`Remove ${material.filename}`}
                disabled={busy}
                onClick={() => remove.mutate(material)}
              >
                <X size={14} />
              </IconButton>
            </div>
          ))}
        </RowCard>
      ) : null}
      <input
        ref={inputRef}
        type="file"
        className="hidden"
        onChange={(event) => {
          const file = event.target.files?.[0];
          event.target.value = "";
          if (file) upload.mutate(file);
        }}
      />
      <Button
        variant="outline"
        disabled={busy}
        onClick={() => inputRef.current?.click()}
      >
        <Plus size={14} />
        <Trans>Add file</Trans>
      </Button>
    </div>
  );
}
