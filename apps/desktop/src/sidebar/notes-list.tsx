import { Plural, Trans, useLingui } from "@lingui/react/macro";
import { useState } from "react";

import { X } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { focusRingClassName } from "@anlg/ui/lib/focus-ring";
import { cn } from "@anlg/utils";

import { ListHeader } from "./list-header";
import { useSidebarNotes } from "./note-filter";
import { SidebarNoteFilterMenu } from "./note-filter-menu";
import { TimelineView } from "./timeline";
import { useTimelineSessionsTable } from "./timeline/queries";
import {
  filterTimelineSessionsByFolder,
  filterTimelineSessionsBySearch,
} from "./timeline/utils";

import { useFolderSelection } from "~/folders/selection";
import { openFolder } from "~/main/nav";
import { resolvedFolderIcon } from "~/session/folder-icon";
import { folderDisplayName } from "~/session/folders";
import { useFolderIcons, useFolderPaths } from "~/session/queries";
import { openSettingsPage } from "~/settings/links";
import { SearchBox } from "~/shared/ui/search-box";
import { Segments } from "~/shared/ui/segments";
import { useTabs } from "~/store/zustand/tabs";
import { TagTree } from "~/tags/tag-tree";
import { TemplateIconGlyph } from "~/templates/template-icon";

export function NotesNav() {
  const folderFilter = useSidebarNotes((state) => state.folderFilter);
  return folderFilter === null ? (
    <AllNotes />
  ) : (
    <FolderNotes key={folderFilter} path={folderFilter} />
  );
}

function AllNotes() {
  const { t } = useLingui();
  const list = useSidebarNotes((state) => state.list);
  const setList = useSidebarNotes((state) => state.setList);
  const tagFilter = useSidebarNotes((state) => state.tagFilter);
  const [query, setQuery] = useState("");

  return (
    <div className="flex h-full min-h-0 flex-col">
      <ListHeader title={t`Notes`}>
        <SidebarNoteFilterMenu />
      </ListHeader>
      <div className="flex flex-col gap-2 px-px pb-2">
        <Segments
          fill
          label={t`List`}
          items={[
            { value: "notes", label: t`Notes` },
            { value: "tags", label: t`Tags` },
          ]}
          value={list}
          onChange={(next) => {
            setList(next);
            setQuery("");
            // A tag's page belongs to the tags list.
            const { currentTab, openNew } = useTabs.getState();
            if (next === "notes" && currentTab?.type === "tag") {
              openNew({ type: "notes" });
            }
          }}
        />
        <SearchBox
          value={query}
          onChange={setQuery}
          placeholder={
            list === "tags" ? t`Search tags...` : t`Search notes or #tag...`
          }
        />
        {list === "notes" && tagFilter ? (
          <TagFilterChip tag={tagFilter} query={query} />
        ) : null}
      </div>
      {list === "tags" ? (
        <div className="scrollbar-hide flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto pb-4">
          <TagTree query={query} />
          <Button
            variant="ghost"
            size="sm"
            className="self-start"
            onClick={() => openSettingsPage("notes", "folders-and-tags")}
          >
            <Trans>Tag settings</Trans>
          </Button>
        </div>
      ) : (
        <div className="relative min-h-0 flex-1">
          <TimelineView query={query} tagFilter={tagFilter} />
        </div>
      )}
    </div>
  );
}

function TagFilterChip({ tag, query }: { tag: string; query: string }) {
  const { t } = useLingui();
  const setTagFilter = useSidebarNotes((state) => state.setTagFilter);
  const sessions = useTimelineSessionsTable();
  const count = Object.keys(
    filterTimelineSessionsBySearch(sessions, { tag, query }) ?? {},
  ).length;
  return (
    <div className="flex items-center gap-1.5">
      <span className="bg-foreground text-card inline-flex h-6 min-w-0 items-center gap-1 rounded-sm pl-1.5 text-xs">
        <span className="truncate">#{tag}</span>
        <button
          type="button"
          aria-label={t`Clear filter`}
          onClick={() => setTagFilter(null)}
          className={cn([
            "flex size-6 items-center justify-center rounded-sm",
            focusRingClassName,
          ])}
        >
          <X size={11} />
        </button>
      </span>
      <span className="text-muted-foreground text-xs">
        <Plural value={count} one="# note" other="# notes" />
      </span>
    </div>
  );
}

function FolderNotes({ path }: { path: string }) {
  const { t } = useLingui();
  const folders = useFolderPaths();
  const icons = useFolderIcons();
  const iconOverrides = useFolderSelection((state) => state.iconOverrides);
  const onOverview = useTabs(
    ({ currentTab }) => currentTab?.type === "folders",
  );
  const sessions = useTimelineSessionsTable();
  const [query, setQuery] = useState("");
  const isEmpty =
    Object.keys(filterTimelineSessionsByFolder(sessions, path) ?? {}).length ===
    0;
  const subfolders = folders.filter(
    (folder) =>
      folder.startsWith(`${path}/`) &&
      !folder.slice(path.length + 1).includes("/"),
  );
  const glyph = (folder: string) => (
    <TemplateIconGlyph
      icon={resolvedFolderIcon(folder, icons, iconOverrides)}
      className="text-icon-muted size-4 shrink-0 text-sm"
    />
  );
  const rowClassName = cn([
    "text-ui flex h-7 w-full shrink-0 items-center gap-2 rounded-md px-2 text-left",
    focusRingClassName,
  ]);

  return (
    <div className="flex h-full min-h-0 flex-col">
      <ListHeader title={folderDisplayName(path)} icon={glyph(path)} />
      <div className="flex flex-col gap-2 px-px pb-2">
        <SearchBox
          value={query}
          onChange={setQuery}
          placeholder={t`Search this folder...`}
        />
        <div className="flex flex-col gap-0.5">
          <button
            type="button"
            aria-current={onOverview ? "page" : undefined}
            onClick={() => openFolder(path)}
            className={cn([
              rowClassName,
              onOverview ? "bg-layer-2" : "hover:bg-hover",
            ])}
          >
            <Trans>Folder overview</Trans>
          </button>
          {subfolders.map((folder) => (
            <button
              key={folder}
              type="button"
              onClick={() => openFolder(folder)}
              className={cn([rowClassName, "hover:bg-hover"])}
            >
              {glyph(folder)}
              <span className="truncate">{folderDisplayName(folder)}</span>
            </button>
          ))}
        </div>
      </div>
      <div className="relative min-h-0 flex-1">
        {isEmpty ? (
          <p className="text-muted-foreground px-3 py-6 text-center text-sm">
            <Trans>No notes here.</Trans>
          </p>
        ) : (
          <TimelineView query={query} folderFilter={path} />
        )}
      </div>
    </div>
  );
}
