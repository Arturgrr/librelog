import { useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { type DragEvent, useState } from "react";

import { CaretRight, Plus } from "@anlg/ui/components/icons";
import { toast } from "@anlg/ui/components/ui/toast";
import { cn } from "@anlg/utils";

import { openFolder } from "./nav";

import {
  hasSessionContextDragData,
  readSessionMentionDragData,
} from "~/chat/context/session-drag";
import { useCollapsedFolders } from "~/folders/collapsed";
import { useFolderDialog, useRequestFolderMove } from "~/folders/dialog-state";
import {
  endFolderDrag,
  folderDropTarget,
  startFolderDrag,
  useFolderDrag,
} from "~/folders/drag";
import { tellAutomations } from "~/folders/membership";
import { useFolderNoteCounts } from "~/folders/note-counts";
import { useFolderSelection } from "~/folders/selection";
import { resolvedFolderIcon } from "~/session/folder-icon";
import { folderDisplayName } from "~/session/folders";
import {
  updateSession,
  useFolderIcons,
  useFolderPaths,
} from "~/session/queries";
import { useNativeContextMenu } from "~/shared/hooks/useNativeContextMenu";
import { IconButton } from "~/shared/ui/icon-button";
import { NAV_INDENT_PX, NavLabel, NavRow } from "~/shared/ui/nav-row";
import { useSidebarNotes } from "~/sidebar/note-filter";
import { useTabs } from "~/store/zustand/tabs";
import { TemplateIconGlyph } from "~/templates/template-icon";

export function FolderTree({ rail }: { rail: boolean }) {
  const { t } = useLingui();
  const folders = useFolderPaths();
  const icons = useFolderIcons();
  const iconOverrides = useFolderSelection((state) => state.iconOverrides);
  const folderFilter = useSidebarNotes((state) => state.folderFilter);
  const inFolder = useTabs(
    ({ currentTab }) =>
      currentTab?.type === "folders" || currentTab?.type === "sessions",
  );
  const counts = useFolderNoteCounts();
  const collapsed = useCollapsedFolders((state) => state.paths);
  const toggle = useCollapsedFolders((state) => state.toggle);
  const show = useFolderDialog((state) => state.show);
  const dragged = useFolderDrag((state) => state.path);
  const topLevel = useFolderDrop("");

  const under = (path: string, prefix: string) => path.startsWith(`${prefix}/`);
  const visible = folders.filter((path) =>
    rail
      ? !path.includes("/")
      : !collapsed.some((prefix) => under(path, prefix)),
  );

  return (
    <nav aria-label={t`Folders`} className="flex flex-col gap-0.5">
      {rail ? (
        <hr className="border-border-muted" />
      ) : (
        <div
          {...topLevel.handlers}
          className={cn([
            "rounded-sm",
            topLevel.dropping && "outline-ring outline-1",
          ])}
        >
          <NavLabel
            action={
              <IconButton
                label={t`New folder`}
                className="size-6"
                onClick={() => show({ kind: "create", parent: "" })}
              >
                <Plus size={14} />
              </IconButton>
            }
          >
            {dragged?.includes("/")
              ? t`Drop here for the top level`
              : t`Folders`}
          </NavLabel>
        </div>
      )}
      {visible.map((path) => (
        <FolderRow
          key={path}
          path={path}
          rail={rail}
          active={inFolder && folderFilter === path}
          count={counts.get(path) ?? 0}
          expanded={
            folders.some((folder) => under(folder, path))
              ? !collapsed.includes(path)
              : null
          }
          icon={
            <TemplateIconGlyph
              icon={resolvedFolderIcon(path, icons, iconOverrides)}
              className="size-4 text-sm"
            />
          }
          onToggle={() => toggle(path)}
        />
      ))}
    </nav>
  );
}

/** Lets a folder be dropped on `parent`, or on the top level when it is "". */
function useFolderDrop(parent: string) {
  const [over, setOver] = useState(false);
  const move = useRequestFolderMove();
  const from = useFolderDrag((state) => state.path);
  const to = folderDropTarget(from, parent);
  return {
    dropping: over && to !== null,
    handlers: {
      onDragOver: (event: DragEvent<HTMLElement>) => {
        if (!to) return;
        event.preventDefault();
        event.dataTransfer.dropEffect = "move";
        setOver(true);
      },
      onDragLeave: () => setOver(false),
      onDrop: (event: DragEvent<HTMLElement>) => {
        setOver(false);
        if (!from || !to) return;
        event.preventDefault();
        endFolderDrag();
        move.mutate({ from, to });
      },
    },
  };
}

function FolderRow({
  path,
  rail,
  active,
  count,
  expanded,
  icon,
  onToggle,
}: {
  path: string;
  rail: boolean;
  active: boolean;
  count: number;
  expanded: boolean | null;
  icon: React.ReactNode;
  onToggle: () => void;
}) {
  const { t } = useLingui();
  const [dropping, setDropping] = useState(false);
  const folder = useFolderDrop(path);
  const show = useFolderDialog((state) => state.show);
  const move = useMutation({
    mutationFn: async (sessionId: string) => {
      await updateSession(sessionId, { folder_id: path });
      await tellAutomations(sessionId);
    },
    onSuccess: () => toast.success(t`Note moved to ${path}`),
    onError: () => toast.error(t`Could not move the note.`),
  });
  const showMenu = useNativeContextMenu([
    { id: "open-folder", text: t`Open`, action: () => openFolder(path) },
    {
      id: "new-subfolder",
      text: t`New subfolder…`,
      action: () => show({ kind: "create", parent: path }),
    },
    {
      id: "rename-folder",
      text: t`Rename…`,
      action: () => show({ kind: "rename", path }),
    },
    {
      id: "move-folder",
      text: t`Move to…`,
      action: () => show({ kind: "move", path }),
    },
    { separator: true },
    {
      id: "delete-folder",
      text: t`Delete…`,
      action: () => show({ kind: "delete", path }),
    },
  ]);
  const depth = rail ? 0 : path.split("/").length - 1;
  const name = folderDisplayName(path);

  return (
    <div className="relative">
      <NavRow
        collapsed={rail}
        iconNode={icon}
        label={name}
        indent={rail ? 0 : depth + 1}
        active={active}
        dropping={dropping || folder.dropping}
        aside={
          count ? <span className="text-faint text-small">{count}</span> : null
        }
        onClick={() => openFolder(path)}
        onContextMenu={(event) => void showMenu(event)}
        onDragStart={(event) => startFolderDrag(event, path)}
        onDragEnd={endFolderDrag}
        onDragOver={(event) => {
          if (!hasSessionContextDragData(event.dataTransfer)) {
            folder.handlers.onDragOver(event);
            return;
          }
          event.preventDefault();
          setDropping(true);
        }}
        onDragLeave={() => {
          setDropping(false);
          folder.handlers.onDragLeave();
        }}
        onDrop={(event) => {
          setDropping(false);
          const session = readSessionMentionDragData(event.dataTransfer);
          if (!session) {
            folder.handlers.onDrop(event);
            return;
          }
          event.preventDefault();
          move.mutate(session.id);
        }}
      />
      {expanded === null || rail ? null : (
        <button
          type="button"
          aria-label={expanded ? t`Collapse ${name}` : t`Expand ${name}`}
          aria-expanded={expanded}
          onClick={onToggle}
          style={{ left: 3 + depth * NAV_INDENT_PX }}
          className="text-icon-muted hover:text-icon absolute top-1.5 flex size-4 items-center justify-center"
        >
          <CaretRight
            size={12}
            className={cn(["transition-transform", expanded && "rotate-90"])}
          />
        </button>
      )}
    </div>
  );
}
