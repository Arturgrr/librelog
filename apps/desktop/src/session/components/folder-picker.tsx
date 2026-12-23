import { useLingui } from "@lingui/react/macro";
import { useCallback, useMemo, useState } from "react";

import {
  commands as windowsCommands,
  getCurrentWebviewWindowLabel,
} from "@anlg/plugin-windows";
import { CaretRight, Check, Folder, Plus } from "@anlg/ui/components/icons";
import {
  Command,
  CommandEmpty,
  CommandGroup,
  CommandInput,
  CommandItem,
  CommandList,
} from "@anlg/ui/components/ui/command";
import {
  AppFloatingPanel,
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@anlg/ui/components/ui/popover";
import { toast } from "@anlg/ui/components/ui/toast";
import { focusRingClassName } from "@anlg/ui/lib/focus-ring";
import { cn } from "@anlg/utils";

import { useFolderSelection } from "~/folders/selection";
import { createNamedFolder, folderError } from "~/session/folder-catalog";
import { resolvedFolderIcon } from "~/session/folder-icon";
import { normalizeFolderPath } from "~/session/folders";
import {
  setSessionExtraFolder,
  useFolderIcons,
  useFolderPaths,
  useSession,
  useSessionExtraFolders,
  useUpdateSession,
} from "~/session/queries";
import { foldersNavigationEvent } from "~/shared/folders-navigation";
import { crossesSpaces } from "~/spaces/moving";
import {
  isInFolder,
  teamOfFolder,
  useNoteSpace,
  useTeams,
} from "~/spaces/queries";
import { useTabs } from "~/store/zustand/tabs";
import { TemplateIconGlyph } from "~/templates/template-icon";

const filterFolders = (value: string, search: string) => {
  const haystack = value.toLocaleLowerCase();
  const needle = search.toLocaleLowerCase();
  return haystack.includes(needle) ? 1 : 0;
};

export function FolderPicker({
  sessionId,
  align = "start",
}: {
  sessionId: string;
  align?: "start" | "end";
}) {
  const { t } = useLingui();
  const [open, setOpen] = useState(false);
  const currentPath = normalizeFolderPath(
    useSession(sessionId)?.folder_id ?? "",
  );
  const folderIcons = useFolderIcons();
  const extraCount = useSessionExtraFolders(sessionId).length;

  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <button
          type="button"
          data-tauri-drag-region="false"
          role="combobox"
          aria-expanded={open}
          aria-label={
            currentPath ? t`Folder: ${currentPath}` : t`Select folder`
          }
          title={currentPath ? currentPath : t`Select folder`}
          className={cn([
            "flex h-7 items-center rounded-md [&_svg]:size-4",
            currentPath
              ? "max-w-36 min-w-0 gap-1 px-1.5 @max-[480px]:w-7 @max-[480px]:gap-0 @max-[480px]:px-0"
              : "w-7 justify-center",
            "text-muted-foreground hover:bg-hover hover:text-foreground active:bg-pressed",
            focusRingClassName,
            open && "bg-pressed text-foreground",
          ])}
        >
          {currentPath ? (
            <TemplateIconGlyph
              icon={resolvedFolderIcon(currentPath, folderIcons)}
              className="size-4 shrink-0"
            />
          ) : (
            <Folder className="size-4 shrink-0" />
          )}
          {currentPath ? (
            <span className="min-w-0 truncate text-xs text-neutral-600 @max-[480px]:sr-only dark:text-neutral-300">
              {currentPath}
            </span>
          ) : null}
          {currentPath && extraCount > 0 ? (
            <span className="shrink-0 text-[11px] text-neutral-500 @max-[480px]:sr-only">
              +{extraCount}
            </span>
          ) : null}
        </button>
      </PopoverTrigger>
      <PopoverContent
        variant="app"
        align={align}
        className="w-56 overflow-hidden pb-0"
      >
        <FolderPickerContent
          sessionId={sessionId}
          onClose={() => setOpen(false)}
        />
      </PopoverContent>
    </Popover>
  );
}

export function FolderPickerContent({
  sessionId,
  onClose,
  selectedPath,
  onSelectFolder,
}: {
  sessionId?: string;
  onClose: () => void;
  selectedPath?: string;
  onSelectFolder?: (folderPath: string) => void | Promise<void>;
}) {
  const { t } = useLingui();
  const [query, setQuery] = useState("");
  const folderId = useSession(sessionId ?? "")?.folder_id ?? "";
  const folderPaths = useFolderPaths();
  const folderIcons = useFolderIcons();
  const updateSession = useUpdateSession(sessionId ?? "");
  // Only a note's own picker files it in extra folders; pickers that choose
  // a folder for something else just pick one.
  const managesExtraFolders = Boolean(sessionId) && !onSelectFolder;
  const extraFolders = useSessionExtraFolders(
    managesExtraFolders ? (sessionId ?? "") : "",
  );
  const openNew = useTabs((state) => state.openNew);
  const setSelectedPath = useFolderSelection((state) => state.setSelectedPath);
  const currentPath = normalizeFolderPath(selectedPath ?? folderId) ?? "";
  const [highlighted, setHighlighted] = useState(currentPath);
  const teams = useTeams();
  const team = useNoteSpace(sessionId)?.team ?? null;
  const folders = useMemo(() => {
    const all =
      currentPath && !folderPaths.includes(currentPath)
        ? collectWithCurrent(folderPaths, currentPath)
        : folderPaths;
    // A note is filed among its own space's folders; the chip next to its
    // title is what moves it to another space.
    return sessionId
      ? all.filter(
          (path) => teamOfFolder(teams, path)?.spaceId === team?.spaceId,
        )
      : all;
  }, [currentPath, folderPaths, sessionId, team, teams]);
  const trimmedQuery = query.trim();
  const typedPath = normalizeFolderPath(trimmedQuery);
  // A new folder for a company's note is made inside the company's.
  const normalizedQuery =
    team && typedPath && !isInFolder(typedPath, team.rootFolder)
      ? `${team.rootFolder}/${typedPath}`
      : typedPath;
  const canCreateFolder =
    Boolean(normalizedQuery) && !folders.includes(normalizedQuery ?? "");
  const folderName = normalizedQuery ?? "";

  const handleSelect = useCallback(
    (nextFolderId: string) => {
      const normalized = normalizeFolderPath(nextFolderId);
      if (normalized === null) {
        return;
      }

      onClose();
      if (normalized === currentPath) {
        return;
      }

      void (async () => {
        try {
          if (
            sessionId &&
            !onSelectFolder &&
            (await crossesSpaces(sessionId, normalized))
          ) {
            return;
          }
          if (normalized && !folderPaths.includes(normalized)) {
            await createNamedFolder(normalized);
            setSelectedPath(normalized);
          }
          if (onSelectFolder) {
            await onSelectFolder(normalized);
          } else if (sessionId) {
            await updateSession({ folder_id: normalized });
          }
        } catch (error) {
          console.error("[folder-picker] failed to update folder", error);
          toast.error(folderError(error));
        }
      })();
    },
    [
      currentPath,
      folderPaths,
      onClose,
      onSelectFolder,
      setSelectedPath,
      updateSession,
    ],
  );

  const handleSeeAllFolders = useCallback(() => {
    onClose();
    if (getCurrentWebviewWindowLabel() === "main") {
      if (currentPath) {
        setSelectedPath(currentPath);
      }
      openNew({ type: "folders" });
      return;
    }
    void openFoldersInMainWindow(currentPath);
  }, [currentPath, onClose, openNew, setSelectedPath]);

  return (
    <div className="flex flex-col">
      <AppFloatingPanel className="overflow-hidden">
        <Command
          filter={filterFolders}
          value={highlighted}
          onValueChange={setHighlighted}
          className="rounded-[inherit] border-0 bg-transparent **:[[cmdk-input-wrapper]]:h-8 **:[[cmdk-input-wrapper]]:px-2.5"
        >
          <CommandInput
            placeholder={t`Search or create folder`}
            value={query}
            onValueChange={setQuery}
            className="h-8 py-0"
          />
          <CommandList className="p-1">
            <CommandEmpty className="text-muted-foreground px-2.5 py-2 text-left text-sm">
              {trimmedQuery
                ? normalizedQuery === null
                  ? t`Enter a valid folder name.`
                  : t`No folders found.`
                : t`No folders yet.`}
            </CommandEmpty>
            {folders.length > 0 ? (
              <CommandGroup>
                {folders.map((path) => (
                  <CommandItem
                    key={path}
                    value={path}
                    onSelect={() =>
                      handleSelect(path === currentPath ? "" : path)
                    }
                    className="group cursor-pointer"
                  >
                    <TemplateIconGlyph
                      icon={resolvedFolderIcon(path, folderIcons)}
                      className="size-4 opacity-70"
                    />
                    <span className="min-w-0 flex-1 truncate">{path}</span>
                    {path === currentPath ? (
                      <Check className="size-4 shrink-0" />
                    ) : managesExtraFolders && sessionId ? (
                      <ExtraFolderToggle
                        sessionId={sessionId}
                        path={path}
                        included={extraFolders.includes(path)}
                      />
                    ) : null}
                  </CommandItem>
                ))}
              </CommandGroup>
            ) : null}
            {canCreateFolder && normalizedQuery ? (
              <CommandGroup>
                <CommandItem
                  value={`create-folder ${normalizedQuery}`}
                  onSelect={() => handleSelect(normalizedQuery)}
                  className="cursor-pointer"
                >
                  <Plus className="size-4 shrink-0" />
                  <span className="min-w-0 flex-1 truncate">
                    {t`Create "${folderName}"`}
                  </span>
                </CommandItem>
              </CommandGroup>
            ) : null}
          </CommandList>
        </Command>
      </AppFloatingPanel>
      <button
        type="button"
        onClick={handleSeeAllFolders}
        className={cn([
          "flex w-full items-center justify-center gap-1 px-3 py-1.5 text-xs font-medium",
          "text-muted-foreground hover:bg-accent hover:text-foreground transition-colors",
        ])}
      >
        {t`See all folders`}
        <CaretRight className="h-3.5 w-3.5" />
      </button>
    </div>
  );
}

/** Files the note in another folder too, without moving it there. */
function ExtraFolderToggle({
  sessionId,
  path,
  included,
}: {
  sessionId: string;
  path: string;
  included: boolean;
}) {
  const { t } = useLingui();
  const label = included ? t`Remove from ${path}` : t`Also keep in ${path}`;
  return (
    <button
      type="button"
      aria-pressed={included}
      aria-label={label}
      title={label}
      // The row itself moves the note; this button only adds or removes it.
      onPointerDown={(event) => event.stopPropagation()}
      onClick={(event) => {
        event.stopPropagation();
        void setSessionExtraFolder(sessionId, path, !included).catch(
          (error: unknown) =>
            console.error("[folder-picker] failed to update folders", error),
        );
      }}
      className={cn([
        "flex size-5 shrink-0 items-center justify-center rounded [&_svg]:size-3.5",
        "hover:bg-hover",
        included
          ? "text-muted-foreground"
          : "text-muted-foreground/0 group-hover:text-muted-foreground focus-visible:text-muted-foreground group-data-[selected=true]:text-muted-foreground",
        focusRingClassName,
      ])}
    >
      {included ? <Check /> : <Plus />}
    </button>
  );
}

async function openFoldersInMainWindow(folderPath: string) {
  const event = foldersNavigationEvent(folderPath);
  const shown = await windowsCommands.windowShow({ type: "main" });
  if (shown.status === "error") {
    console.error("[folder-picker] failed to show main window", shown.error);
    return;
  }
  await emitFoldersNavigation(event);
}

async function emitFoldersNavigation(event: {
  path: string;
  search: { path: string } | null;
}) {
  const emitted = await windowsCommands.windowEmitNavigate(
    { type: "main" },
    event,
  );
  if (emitted.status === "error") {
    console.error("[folder-picker] failed to open folders", emitted.error);
  }
}

function collectWithCurrent(folderPaths: string[], currentPath: string) {
  return [...folderPaths, currentPath].sort((left, right) =>
    left.localeCompare(right),
  );
}
