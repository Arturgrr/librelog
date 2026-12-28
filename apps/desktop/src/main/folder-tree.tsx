import { useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { useState } from "react";
import { create } from "zustand";

import { CaretRight, Plus } from "@anlg/ui/components/icons";
import { toast } from "@anlg/ui/components/ui/toast";
import { cn } from "@anlg/utils";

import { openFolder } from "./nav";

import {
  hasSessionContextDragData,
  readSessionMentionDragData,
} from "~/chat/context/session-drag";
import { useFolderSelection } from "~/folders/selection";
import { createNamedFolder } from "~/session/folder-catalog";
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
import { setWebviewState } from "~/shared/webview-state";
import { FolderNameDialog } from "~/sidebar/folder-name-dialog";
import { useSidebarNotes } from "~/sidebar/note-filter";
import { useTimelineSessionsTable } from "~/sidebar/timeline/queries";
import { useTabs } from "~/store/zustand/tabs";
import { TemplateIconGlyph } from "~/templates/template-icon";

const COLLAPSED_KEY = "librelog:collapsed-folders";

const useCollapsedFolders = create<{
  paths: string[];
  toggle: (path: string) => void;
}>((set) => ({
  paths: readCollapsedFolders(),
  toggle: (path) =>
    set((state) => {
      const paths = state.paths.includes(path)
        ? state.paths.filter((item) => item !== path)
        : [...state.paths, path];
      setWebviewState(COLLAPSED_KEY, JSON.stringify(paths));
      return { paths };
    }),
}));

function readCollapsedFolders(): string[] {
  try {
    const value: unknown = JSON.parse(
      window.localStorage.getItem(COLLAPSED_KEY) ?? "[]",
    );
    return Array.isArray(value)
      ? value.filter((item) => typeof item === "string")
      : [];
  } catch {
    return [];
  }
}

export function useFolderNoteCounts(): Map<string, number> {
  const sessions = useTimelineSessionsTable();
  const counts = new Map<string, number>();
  for (const row of Object.values(sessions ?? {})) {
    const parents = new Set<string>();
    for (const path of [row.folder_id ?? "", ...(row.extra_folder_ids ?? [])]) {
      if (!path) continue;
      const parts = path.split("/");
      for (let end = 1; end <= parts.length; end++) {
        parents.add(parts.slice(0, end).join("/"));
      }
    }
    for (const path of parents) counts.set(path, (counts.get(path) ?? 0) + 1);
  }
  return counts;
}

export function FolderTree({ rail }: { rail: boolean }) {
  const { t } = useLingui();
  const folders = useFolderPaths();
  const icons = useFolderIcons();
  const iconOverrides = useFolderSelection((state) => state.iconOverrides);
  const deletedPrefixes = useFolderSelection((state) => state.deletedPrefixes);
  const folderFilter = useSidebarNotes((state) => state.folderFilter);
  const inFolder = useTabs(
    ({ currentTab }) =>
      currentTab?.type === "folders" || currentTab?.type === "sessions",
  );
  const counts = useFolderNoteCounts();
  const collapsed = useCollapsedFolders((state) => state.paths);
  const toggle = useCollapsedFolders((state) => state.toggle);
  const [creating, setCreating] = useState<{ parent: string } | null>(null);

  const under = (path: string, prefix: string) => path.startsWith(`${prefix}/`);
  const visible = folders.filter(
    (path) =>
      !deletedPrefixes.some(
        (prefix) => path === prefix || under(path, prefix),
      ) &&
      (rail
        ? !path.includes("/")
        : !collapsed.some((prefix) => under(path, prefix))),
  );

  return (
    <nav aria-label={t`Folders`} className="flex flex-col gap-0.5">
      {rail ? (
        <hr className="border-border-muted" />
      ) : (
        <NavLabel
          action={
            <IconButton
              label={t`New folder`}
              className="size-6"
              onClick={() => setCreating({ parent: "" })}
            >
              <Plus size={14} />
            </IconButton>
          }
        >
          {t`Folders`}
        </NavLabel>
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
          onNewSubfolder={() => setCreating({ parent: path })}
        />
      ))}
      <FolderNameDialog
        open={creating !== null}
        title={
          creating?.parent
            ? t`New folder in ${folderDisplayName(creating.parent)}`
            : t`New folder`
        }
        confirmLabel={t`Create`}
        onOpenChange={(open) => {
          if (!open) setCreating(null);
        }}
        onSubmit={async (name) => {
          const parent = creating?.parent;
          openFolder(
            await createNamedFolder(parent ? `${parent}/${name}` : name),
          );
        }}
      />
    </nav>
  );
}

function FolderRow({
  path,
  rail,
  active,
  count,
  expanded,
  icon,
  onToggle,
  onNewSubfolder,
}: {
  path: string;
  rail: boolean;
  active: boolean;
  count: number;
  expanded: boolean | null;
  icon: React.ReactNode;
  onToggle: () => void;
  onNewSubfolder: () => void;
}) {
  const { t } = useLingui();
  const [dropping, setDropping] = useState(false);
  const move = useMutation({
    mutationFn: (sessionId: string) =>
      updateSession(sessionId, { folder_id: path }),
    onSuccess: () => toast.success(t`Note moved to ${path}`),
    onError: () => toast.error(t`Could not move the note.`),
  });
  const showMenu = useNativeContextMenu([
    { id: "open-folder", text: t`Open`, action: () => openFolder(path) },
    { id: "new-subfolder", text: t`New subfolder…`, action: onNewSubfolder },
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
        dropping={dropping}
        aside={
          count ? <span className="text-faint text-small">{count}</span> : null
        }
        onClick={() => openFolder(path)}
        onContextMenu={(event) => void showMenu(event)}
        onDragOver={(event) => {
          if (!hasSessionContextDragData(event.dataTransfer)) return;
          event.preventDefault();
          setDropping(true);
        }}
        onDragLeave={() => setDropping(false)}
        onDrop={(event) => {
          setDropping(false);
          const session = readSessionMentionDragData(event.dataTransfer);
          if (!session) return;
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
