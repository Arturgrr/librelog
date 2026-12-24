import { Trans, useLingui } from "@lingui/react/macro";
import { useQuery } from "@tanstack/react-query";
import { Command as CommandPrimitive } from "cmdk";
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
} from "react";
import { useHotkeys } from "react-hotkeys-hook";
import { useDebounceValue } from "usehooks-ts";

import type { SemanticSearchResult } from "@anlg/plugin-semantic-search";
import {
  FileText,
  Folder,
  Gear,
  Hash,
  Sparkle,
  MagnifyingGlass,
  X,
  type Icon,
} from "@anlg/ui/components/icons";
import {
  Dialog,
  DialogContent,
  DialogTitle,
} from "@anlg/ui/components/ui/dialog";
import { cn } from "@anlg/utils";

import { openDestination, useNavDestinations } from "~/main/nav";
import { searchByMeaning, useSemanticSearchReady } from "~/search/semantic";
import { jumpTranscriptTo } from "~/session/chapters/jump";
import { formatTimestamp } from "~/session/chapters/rules";
import { useSessionSummaries } from "~/session/queries";
import { useSessionPeopleAndFolders } from "~/session/queries/people-and-folders";
import { revealSetting } from "~/settings/links";
import {
  type SettingId,
  searchSettings,
  settingPlace,
} from "~/settings/search-index";
import {
  type CommandAction,
  filterActions,
  useCommandActions,
} from "~/shared/command-palette/actions";
import { opensCommandPalette } from "~/shared/command-palette/shortcut";
import { useMainContentCenterOffset } from "~/shared/main/content-offset";
import { useShortcutKeys } from "~/shortcuts/bindings";
import { useSidebarNotes } from "~/sidebar/note-filter";
import { useSettingsNavGroups } from "~/sidebar/settings-nav-groups";
import { type TabInput, useTabs } from "~/store/zustand/tabs";
import { openTag } from "~/tags/open";
import { useTagTree } from "~/tags/queries";

const MAX_RECENT_DISPLAY = 5;
const MIN_MEANING_QUERY = 3;
// Actions shown beside recent notes before anything is typed in search.
const SUGGESTED_ACTIONS = 5;
const MAX_MATCHED_ACTIONS = 8;
const MAX_SETTING_RESULTS = 8;
const MAX_FOLDER_RESULTS = 5;
const MAX_TAG_RESULTS = 5;

/**
 * Search opens notes first; commands, the palette's own shortcut, lists the
 * app's actions first and leaves out notes other than recent ones.
 */
export type PaletteMode = "search" | "commands";

interface OpenNoteDialogProps {
  open: boolean;
  mode?: PaletteMode;
  onOpenChange: (open: boolean) => void;
  mainContentCenterOffset?: number;
}

type OpenNoteDialogContextValue = {
  open: () => void;
  openCommands: () => void;
};

type NoteResult = {
  resourceType: "session";
  id: string;
  title: string;
  createdAt: string;
};

type PageResult = {
  id: string;
  label: string;
  hint: string | null;
  groupLabel: string;
  icon: Icon;
  destination: TabInput;
};

const OpenNoteDialogContext = createContext<OpenNoteDialogContextValue | null>(
  null,
);

export function OpenNoteDialogProvider({
  children,
}: {
  children: React.ReactNode;
}) {
  const [mode, setMode] = useState<PaletteMode | null>(null);
  const mainContentCenterOffset = useMainContentCenterOffset();
  const paletteKeys = useShortcutKeys("command_palette_shortcut").join();

  const openDialog = useCallback(() => {
    setMode("search");
  }, []);
  const openCommands = useCallback(() => {
    setMode("commands");
  }, []);

  useHotkeys("mod+k", openDialog, {
    preventDefault: true,
    enableOnFormTags: true,
    enableOnContentEditable: true,
  });

  // Matched by key code, as the shortcut recorder stores it. A recorder
  // listening for keys stops them before they reach the window.
  useEffect(() => {
    if (!paletteKeys) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (
        !paletteKeys.split(",").some((keys) => opensCommandPalette(event, keys))
      )
        return;
      event.preventDefault();
      setMode("commands");
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [paletteKeys]);

  const value = useMemo(
    () => ({ open: openDialog, openCommands }),
    [openDialog, openCommands],
  );

  return (
    <OpenNoteDialogContext.Provider value={value}>
      {children}
      <OpenNoteDialog
        open={mode !== null}
        mode={mode ?? "search"}
        onOpenChange={(next) => {
          if (!next) setMode(null);
        }}
        mainContentCenterOffset={mainContentCenterOffset}
      />
    </OpenNoteDialogContext.Provider>
  );
}

export function useOpenNoteDialog() {
  const context = useContext(OpenNoteDialogContext);
  if (!context) {
    throw new Error(
      "useOpenNoteDialog must be used within OpenNoteDialogProvider",
    );
  }
  return context;
}

export function OpenNoteDialog({
  open,
  mode = "search",
  onOpenChange,
  mainContentCenterOffset = 0,
}: OpenNoteDialogProps) {
  const { i18n, t } = useLingui();
  const commandsMode = mode === "commands";
  const [query, setQuery] = useState("");
  const openCurrent = useTabs((state) => state.openCurrent);
  const openNew = useTabs((state) => state.openNew);
  const recentlyOpenedSessionIds = useTabs(
    (state) => state.recentlyOpenedSessionIds,
  );
  const settingsNavGroups = useSettingsNavGroups();

  const sessions = useSessionSummaries();
  const { people, folders } = useSessionPeopleAndFolders(open);
  // A note is found by its title or by who was in it, name or email.
  const matchesNote = useCallback(
    (note: NoteResult, lowerQuery: string) =>
      note.title.toLowerCase().includes(lowerQuery) ||
      (people.get(note.id)?.includes(lowerQuery) ?? false),
    [people],
  );

  const { main, library } = useNavDestinations();
  const screens: PageResult[] = [
    ...[...main, ...library].map(
      (item): PageResult => ({
        id: `screen-${item.id}`,
        label: item.label,
        hint: null,
        groupLabel: t`Go to`,
        icon: item.icon,
        destination: item.tab,
      }),
    ),
    {
      id: "settings",
      label: t`Settings`,
      hint: null,
      groupLabel: t`Go to`,
      icon: Gear,
      destination: { type: "settings" },
    },
  ];
  const pageResults: PageResult[] = [
    ...screens,
    ...settingsNavGroups.flatMap((group) =>
      group.items.map(
        (item): PageResult => ({
          id: item.id,
          label: item.label,
          hint: t`Settings`,
          groupLabel: group.label,
          icon: item.icon,
          destination: { type: "settings", state: { tab: item.id } },
        }),
      ),
    ),
  ];

  const filteredPages = query.trim()
    ? pageResults.filter((page) => {
        const normalizedQuery = query.trim().toLowerCase();
        return (
          page.label.toLowerCase().includes(normalizedQuery) ||
          page.groupLabel.toLowerCase().includes(normalizedQuery) ||
          page.hint?.toLowerCase().includes(normalizedQuery)
        );
      })
    : commandsMode
      ? pageResults
      : screens;

  const sessionsMap = useMemo(() => {
    return new Map<string, NoteResult>(
      sessions.map((session) => [
        session.id,
        {
          resourceType: "session",
          id: session.id,
          title: session.title || t`Untitled`,
          createdAt: session.created_at,
        },
      ]),
    );
  }, [sessions, t]);

  const allNotesSortedByDate = useMemo(() => {
    return [...sessionsMap.values()].sort((a, b) => {
      if (!a.createdAt || !b.createdAt) return 0;
      return new Date(b.createdAt).getTime() - new Date(a.createdAt).getTime();
    });
  }, [sessionsMap]);

  const recentSessions = useMemo(() => {
    return recentlyOpenedSessionIds
      .slice(0, MAX_RECENT_DISPLAY)
      .map((id) => sessionsMap.get(id))
      .filter((s): s is NoteResult => s !== undefined);
  }, [recentlyOpenedSessionIds, sessionsMap]);

  const recentSessionIdSet = useMemo(() => {
    return new Set(recentSessions.map((s) => s.id));
  }, [recentSessions]);

  const otherNotes = useMemo(() => {
    return allNotesSortedByDate.filter(
      (note) => !recentSessionIdSet.has(note.id),
    );
  }, [allNotesSortedByDate, recentSessionIdSet]);

  const filteredRecentSessions = useMemo(() => {
    if (!query.trim()) return recentSessions;
    const lowerQuery = query.trim().toLowerCase();
    return recentSessions.filter((s) => matchesNote(s, lowerQuery));
  }, [recentSessions, query, matchesNote]);

  const filteredOtherNotes = useMemo(() => {
    if (!query.trim()) return otherNotes;
    const lowerQuery = query.trim().toLowerCase();
    return otherNotes.filter((note) => matchesNote(note, lowerQuery));
  }, [otherNotes, query, matchesNote]);

  const filteredFolders = useMemo(() => {
    const lowerQuery = query.trim().toLowerCase();
    if (!lowerQuery) return [];
    return folders
      .filter((folder) => folder.toLowerCase().includes(lowerQuery))
      .slice(0, MAX_FOLDER_RESULTS);
  }, [folders, query]);

  const tagTree = useTagTree();
  const filteredTags = useMemo(() => {
    const wanted = query.trim().toLowerCase().replace(/^#/, "");
    if (!wanted) return [];
    return tagTree
      .filter(({ path }) => path.includes(wanted))
      .slice(0, MAX_TAG_RESULTS);
  }, [tagTree, query]);

  const semanticReady = useSemanticSearchReady();
  const [meaningQuery] = useDebounceValue(query.trim(), 300);
  const meaning = useQuery({
    queryKey: ["semantic-search", "query", meaningQuery],
    queryFn: () => searchByMeaning({ query: meaningQuery, limit: 8 }),
    enabled: open && semanticReady && meaningQuery.length >= MIN_MEANING_QUERY,
    staleTime: 30_000,
  });
  const meaningResults = useMemo(() => {
    if (!semanticReady || query.trim().length < MIN_MEANING_QUERY) return [];
    const byTitle = new Set([
      ...filteredRecentSessions.map((note) => note.id),
      ...filteredOtherNotes.map((note) => note.id),
    ]);
    return (meaning.data?.meetings ?? []).filter(
      (meeting) => !byTitle.has(meeting.id),
    );
  }, [
    semanticReady,
    query,
    meaning.data,
    filteredRecentSessions,
    filteredOtherNotes,
  ]);

  const actions = useCommandActions();
  const filteredActions = useMemo(() => {
    if (!query.trim())
      return commandsMode ? actions : actions.slice(0, SUGGESTED_ACTIONS);
    const matched = filterActions(actions, query);
    return commandsMode ? matched : matched.slice(0, MAX_MATCHED_ACTIONS);
  }, [actions, commandsMode, query]);

  const pageLabels = new Map(
    settingsNavGroups.flatMap((group) =>
      group.items.flatMap((item) =>
        "destination" in item ? [] : [[item.id, item.label] as const],
      ),
    ),
  );
  const settingResults = searchSettings(
    query,
    (message) => i18n._(message),
    (tab) => pageLabels.get(tab),
  ).slice(0, MAX_SETTING_RESULTS);

  const visibleOtherNotes = commandsMode ? [] : filteredOtherNotes;
  const visibleMeaningResults = commandsMode ? [] : meaningResults;

  const hasAnyResults =
    filteredActions.length > 0 ||
    settingResults.length > 0 ||
    filteredPages.length > 0 ||
    filteredRecentSessions.length > 0 ||
    filteredFolders.length > 0 ||
    filteredTags.length > 0 ||
    visibleOtherNotes.length > 0 ||
    visibleMeaningResults.length > 0;

  const handleOpenChange = useCallback(
    (nextOpen: boolean) => {
      if (!nextOpen) {
        setQuery("");
      }
      onOpenChange(nextOpen);
    },
    [onOpenChange],
  );

  const focusInput = useCallback((node: HTMLInputElement | null) => {
    node?.focus();
  }, []);

  const handleSelect = useCallback(
    (note: NoteResult) => {
      handleOpenChange(false);
      openCurrent({ type: "sessions", id: note.id });
    },
    [handleOpenChange, openCurrent, query],
  );

  const handleSelectMeaning = useCallback(
    (meeting: SemanticSearchResult) => {
      handleOpenChange(false);
      const passage = meeting.passages[0];
      const startMs =
        passage?.source === "transcript" ? (passage.start_ms ?? null) : null;
      if (startMs === null) {
        openCurrent({ type: "sessions", id: meeting.id });
        return;
      }
      openCurrent({
        type: "sessions",
        id: meeting.id,
        state: { view: { type: "transcript" }, autoStart: null },
      });
      // An already open meeting keeps its view, so show the transcript too.
      const { tabs, updateSessionTabState } = useTabs.getState();
      const tab = tabs.find(
        (candidate) =>
          candidate.type === "sessions" && candidate.id === meeting.id,
      );
      if (tab?.type === "sessions" && tab.state.view?.type !== "transcript") {
        updateSessionTabState(tab, {
          ...tab.state,
          view: { type: "transcript" },
        });
      }
      jumpTranscriptTo(meeting.id, startMs);
    },
    [handleOpenChange, openCurrent],
  );

  const handleSelectPage = useCallback(
    (page: PageResult) => {
      handleOpenChange(false);
      openDestination(page.destination);
    },
    [handleOpenChange],
  );

  const handleSelectFolder = (folder: string) => {
    handleOpenChange(false);
    useSidebarNotes.getState().setView("mine", folder);
  };

  const handleSelectTag = (tag: string) => {
    handleOpenChange(false);
    openTag(tag);
  };

  const handleSelectAction = (action: CommandAction) => {
    handleOpenChange(false);
    action.run();
  };

  const handleSelectSetting = (setting: { id: SettingId }) => {
    handleOpenChange(false);
    openNew({ type: "settings", state: settingPlace(setting.id) });
    revealSetting(setting.id);
  };

  const isQueryEmpty = !query.trim();
  const itemClassName = cn([
    "flex h-7 cursor-pointer items-center gap-2 rounded-sm pr-1.5 pl-3",
    "text-foreground text-sm",
    "data-[selected=true]:bg-hover",
  ]);
  const hintClassName = "text-faint text-small font-ui-medium ml-auto shrink-0";

  const actionsSection = filteredActions.length > 0 && {
    key: "actions",
    heading: <Trans>Actions</Trans>,
    items: filteredActions.map((action) => (
      <CommandPrimitive.Item
        key={`action-${action.id}`}
        value={`action-${action.id}`}
        onSelect={() => handleSelectAction(action)}
        className={itemClassName}
      >
        <action.icon className="text-icon-muted h-3.5 w-3.5 shrink-0" />
        <span className="truncate">{action.label}</span>
        {action.hint ? (
          <span className={hintClassName}>{action.hint}</span>
        ) : null}
      </CommandPrimitive.Item>
    )),
  };

  const pagesSection = filteredPages.length > 0 && {
    key: "pages",
    heading: <Trans>Go to</Trans>,
    items: filteredPages.map((page) => (
      <CommandPrimitive.Item
        key={`page-${page.id}`}
        value={`page-${page.id}`}
        onSelect={() => handleSelectPage(page)}
        className={itemClassName}
      >
        <page.icon className="text-icon-muted h-3.5 w-3.5 shrink-0" />
        <span className="truncate">{page.label}</span>
        {page.hint ? <span className={hintClassName}>{page.hint}</span> : null}
      </CommandPrimitive.Item>
    )),
  };

  const settingsSection = settingResults.length > 0 && {
    key: "settings",
    heading: <Trans>Settings</Trans>,
    items: settingResults.map((setting) => (
      <CommandPrimitive.Item
        key={`setting-${setting.id}`}
        value={`setting-${setting.id}`}
        onSelect={() => handleSelectSetting(setting)}
        className={itemClassName}
      >
        <Gear className="text-icon-muted h-3.5 w-3.5 shrink-0" />
        <span className="truncate">{setting.title}</span>
        <span className={hintClassName}>{setting.page}</span>
      </CommandPrimitive.Item>
    )),
  };

  const recentSection = filteredRecentSessions.length > 0 && {
    key: "recent",
    heading: <Trans>Recent</Trans>,
    items: filteredRecentSessions.map((session) => (
      <CommandPrimitive.Item
        key={`recent-${session.id}`}
        value={`recent-${session.id}`}
        onSelect={() => handleSelect(session)}
        className={itemClassName}
      >
        <FileText className="text-icon-muted h-3.5 w-3.5 shrink-0" />
        <span className="truncate">{session.title}</span>
      </CommandPrimitive.Item>
    )),
  };

  const notesSection = visibleOtherNotes.length > 0 && {
    key: "notes",
    heading: <Trans>All Notes</Trans>,
    items: visibleOtherNotes.map((note) => (
      <CommandPrimitive.Item
        key={`${note.resourceType}-${note.id}`}
        value={`${note.resourceType}-${note.id}`}
        onSelect={() => handleSelect(note)}
        className={itemClassName}
      >
        <FileText className="text-icon-muted h-3.5 w-3.5 shrink-0" />
        <span className="truncate">{note.title}</span>
      </CommandPrimitive.Item>
    )),
  };

  const foldersSection = !commandsMode &&
    filteredFolders.length > 0 && {
      key: "folders",
      heading: <Trans>Folders</Trans>,
      items: filteredFolders.map((folder) => (
        <CommandPrimitive.Item
          key={`folder-${folder}`}
          value={`folder-${folder}`}
          onSelect={() => handleSelectFolder(folder)}
          className={itemClassName}
        >
          <Folder className="text-icon-muted h-3.5 w-3.5 shrink-0" />
          <span className="truncate">{folder}</span>
        </CommandPrimitive.Item>
      )),
    };

  const tagsSection = !commandsMode &&
    filteredTags.length > 0 && {
      key: "tags",
      heading: <Trans>Tags</Trans>,
      items: filteredTags.map(({ path, count }) => (
        <CommandPrimitive.Item
          key={`tag-${path}`}
          value={`tag-${path}`}
          onSelect={() => handleSelectTag(path)}
          className={itemClassName}
        >
          <Hash className="text-icon-muted h-3.5 w-3.5 shrink-0" />
          <span className="truncate">{path}</span>
          <span className={hintClassName}>{count}</span>
        </CommandPrimitive.Item>
      )),
    };

  const meaningSection = visibleMeaningResults.length > 0 && {
    key: "meaning",
    heading: <Trans>By meaning</Trans>,
    items: visibleMeaningResults.map((meeting) => {
      const passage = meeting.passages[0];
      return (
        <CommandPrimitive.Item
          key={`meaning-${meeting.id}`}
          value={`meaning-${meeting.id}`}
          onSelect={() => handleSelectMeaning(meeting)}
          className={cn([
            "flex cursor-pointer flex-col items-start gap-0.5 rounded-sm py-1 pr-1.5 pl-3",
            "text-foreground text-sm",
            "data-[selected=true]:bg-hover",
          ])}
        >
          <div className="flex w-full min-w-0 items-center gap-2">
            <Sparkle className="text-icon-muted h-3.5 w-3.5 shrink-0" />
            <span className="truncate">{meeting.title || t`Untitled`}</span>
            {passage?.source === "transcript" && passage.start_ms != null ? (
              <span className={hintClassName}>
                {formatTimestamp(passage.start_ms)}
              </span>
            ) : null}
          </div>
          {passage ? (
            <span className="text-muted-foreground line-clamp-1 w-full pl-5.5 text-xs">
              {passage.excerpt}
            </span>
          ) : null}
        </CommandPrimitive.Item>
      );
    }),
  };

  const sections = (
    commandsMode
      ? [actionsSection, recentSection, pagesSection, settingsSection]
      : isQueryEmpty
        ? [recentSection, actionsSection, pagesSection, notesSection]
        : [
            actionsSection,
            pagesSection,
            settingsSection,
            recentSection,
            tagsSection,
            foldersSection,
            notesSection,
            meaningSection,
          ]
  ).filter((section) => section !== false);

  const title = commandsMode
    ? t`Search actions, notes and pages...`
    : t`Search notes and pages...`;

  if (!open) return null;

  return (
    <Dialog open={open} onOpenChange={handleOpenChange}>
      <DialogContent
        aria-describedby={undefined}
        overlayClassName="bg-scrim"
        overlayChildren={
          <div
            data-open-note-dialog-drag-region
            data-tauri-drag-region
            className="absolute top-0 right-0 left-0 h-[15%]"
            onClick={(event) => event.stopPropagation()}
          />
        }
        className={cn([
          "top-[15%] w-full max-w-lg -translate-y-0 gap-0 border-0 bg-transparent px-4 py-0 shadow-none sm:rounded-none",
          "data-[state=closed]:animate-none data-[state=open]:animate-none",
          "[&>button:last-child]:hidden",
        ])}
        style={{ marginLeft: mainContentCenterOffset }}
        onPointerDownOutside={(event) => {
          const target = event.detail.originalEvent.target;
          if (
            target instanceof Element &&
            target.closest("[data-open-note-dialog-drag-region]")
          ) {
            event.preventDefault();
          }
        }}
      >
        <DialogTitle className="sr-only">{title}</DialogTitle>
        <div
          className={cn([
            "bg-layer-1 rounded-md",
            "shadow-overlay",
            "overflow-hidden",
          ])}
        >
          <CommandPrimitive shouldFilter={false} className="flex flex-col">
            <div className="border-border-muted flex items-center gap-3 border-b px-4 py-3">
              <MagnifyingGlass className="text-icon-muted h-4 w-4 shrink-0" />
              <CommandPrimitive.Input
                ref={focusInput}
                value={query}
                onValueChange={setQuery}
                placeholder={title}
                className={cn([
                  "flex-1 bg-transparent text-sm",
                  "placeholder:text-faint outline-hidden",
                ])}
              />
              <button
                aria-label={t`Close`}
                onClick={() => handleOpenChange(false)}
                className={cn([
                  "h-5 w-5 rounded-sm",
                  "flex items-center justify-center",
                  "hover:bg-hover active:bg-pressed",
                  "text-icon-muted text-xs",
                ])}
              >
                <X className="h-3 w-3" />
              </button>
            </div>

            <CommandPrimitive.List className="max-h-80 overflow-y-auto p-0.5">
              {!hasAnyResults ? (
                <CommandPrimitive.Empty className="text-muted-foreground py-6 text-center text-sm">
                  <Trans>No results found.</Trans>
                </CommandPrimitive.Empty>
              ) : (
                sections.map((section, index) => (
                  <CommandPrimitive.Group
                    key={section.key}
                    className={index < sections.length - 1 ? "pb-1.5" : ""}
                    heading={
                      <div className="flex flex-col gap-3">
                        {index > 0 && (
                          <div className="bg-border-muted mx-2 h-px" />
                        )}
                        <div className="text-faint text-small font-ui-medium px-3 py-1.5">
                          {section.heading}
                        </div>
                      </div>
                    }
                  >
                    {section.items}
                  </CommandPrimitive.Group>
                ))
              )}
            </CommandPrimitive.List>
          </CommandPrimitive>
        </div>
      </DialogContent>
    </Dialog>
  );
}
