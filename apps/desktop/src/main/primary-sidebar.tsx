import { Trans, useLingui } from "@lingui/react/macro";

import {
  Gear,
  MagnifyingGlass,
  NotePencil,
  ShieldCheck,
  Sidebar,
  SidebarSimple,
  Trash,
  Waveform,
} from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { Kbd } from "@anlg/ui/components/ui/kbd";
import { cn } from "@anlg/utils";

import { FolderTree } from "./folder-tree";
import { openDestination, useNavDestinations } from "./nav";

import { useShell } from "~/contexts/shell";
import { ScreenHistoryIndicator } from "~/screen-history/indicator";
import { useConfigValue } from "~/shared/config";
import { useHomeScreen } from "~/shared/home-screen";
import {
  usesWindowsStyleTitleBar,
  useWindowControlsGutter,
  WINDOW_CONTROLS_GUTTER_CLASS,
  WINDOW_CONTROLS_ROW_PADDING_TOP_CLASS,
} from "~/shared/hooks/useWindowControlsGutter";
import {
  PRIMARY_SIDEBAR_RAIL_WIDTH_PX,
  PRIMARY_SIDEBAR_WIDTH_PX,
} from "~/shared/main/layout-widths";
import { useOpenNoteDialog } from "~/shared/open-note-dialog";
import { IconButton } from "~/shared/ui/icon-button";
import { NavLabel, NavRow } from "~/shared/ui/nav-row";
import { useNewNote, useNewNoteAndListen } from "~/shared/useNewNote";
import { useSidebarNotes } from "~/sidebar/note-filter";
import { useTabs } from "~/store/zustand/tabs";
import { useDueTaskCount } from "~/tasks/queries";

export function PrimarySidebar() {
  const { t } = useLingui();
  const { leftsidebar } = useShell();
  const rail = !leftsidebar.expanded;
  const { main, library } = useNavDestinations();
  const active = useActiveDestination();
  const newNote = useNewNote();
  const record = useNewNoteAndListen();
  const { open: search } = useOpenNoteDialog();
  const privacyMode = useConfigValue("privacy_mode");
  const dueTasks = useDueTaskCount();
  const inlineChrome = !usesWindowsStyleTitleBar();
  const gutter = useWindowControlsGutter() && inlineChrome;
  const shortcut = inlineChrome ? "⌘ K" : "Ctrl K";

  return (
    <aside
      data-primary-sidebar
      aria-label={t`Navigation`}
      style={{
        width: rail
          ? gutter
            ? `max(${PRIMARY_SIDEBAR_RAIL_WIDTH_PX}px, calc(76px / var(--anlg-zoom, 1)))`
            : PRIMARY_SIDEBAR_RAIL_WIDTH_PX
          : PRIMARY_SIDEBAR_WIDTH_PX,
      }}
      className="bg-background flex h-full shrink-0 flex-col px-2 pb-2"
    >
      {inlineChrome ? (
        <>
          <div
            data-tauri-drag-region
            className={cn([
              "-mx-2 flex h-12 shrink-0 items-start pr-2",
              gutter
                ? [
                    WINDOW_CONTROLS_GUTTER_CLASS,
                    WINDOW_CONTROLS_ROW_PADDING_TOP_CLASS,
                  ]
                : "pt-[9px] pl-2",
              rail && !gutter && "justify-center",
            ])}
          >
            {rail && gutter ? null : (
              <>
                {rail ? null : (
                  <span data-tauri-drag-region className="flex-1" />
                )}
                <SidebarToggle />
              </>
            )}
          </div>
          {rail && gutter ? (
            <div className="flex justify-center pb-1">
              <SidebarToggle />
            </div>
          ) : null}
        </>
      ) : null}
      <NavRow
        collapsed={rail}
        icon={MagnifyingGlass}
        label={t`Search`}
        aside={<Kbd>{shortcut}</Kbd>}
        onClick={search}
      />
      <div className={cn(["my-2 flex shrink-0 gap-1.5", rail && "flex-col"])}>
        <Button
          type="button"
          variant="outline"
          size={rail ? "icon" : "default"}
          className={rail ? "w-full" : "min-w-0 flex-1"}
          aria-label={t`New note`}
          title={rail ? t`New note` : undefined}
          onClick={newNote}
        >
          <NotePencil size={15} />
          {rail ? null : (
            <span className="truncate">
              <Trans>New note</Trans>
            </span>
          )}
        </Button>
        <Button
          type="button"
          size="icon"
          className={cn([rail && "w-full"])}
          aria-label={t`Record a meeting`}
          title={t`Record a meeting`}
          onClick={record}
        >
          <Waveform size={15} />
        </Button>
      </div>
      <div className="scrollbar-hide flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto py-1">
        <nav aria-label={t`Main`} className="flex flex-col gap-0.5">
          {main.map((item) => (
            <NavRow
              key={item.id}
              collapsed={rail}
              icon={item.icon}
              label={item.label}
              active={active === item.id}
              aside={
                item.id === "tasks" && dueTasks > 0 ? (
                  <span
                    title={t`Due today or overdue`}
                    className="bg-layer-3 text-foreground text-small font-ui-medium rounded-full px-1.5 py-[3px]"
                  >
                    {dueTasks}
                  </span>
                ) : item.id === "captures" ? (
                  <ScreenHistoryIndicator of="replay" />
                ) : null
              }
              onClick={() => openDestination(item.tab)}
            />
          ))}
        </nav>
        <FolderTree rail={rail} />
        <nav aria-label={t`Library`} className="flex flex-col gap-0.5">
          {rail ? (
            <hr className="border-border-muted" />
          ) : (
            <NavLabel>
              <Trans>Library</Trans>
            </NavLabel>
          )}
          {library.map((item) => (
            <NavRow
              key={item.id}
              collapsed={rail}
              icon={item.icon}
              label={item.label}
              active={active === item.id}
              aside={
                item.id === "screen_memory" ? (
                  <ScreenHistoryIndicator of="memory" />
                ) : null
              }
              onClick={() => openDestination(item.tab)}
            />
          ))}
        </nav>
      </div>
      <div className="border-border-muted flex shrink-0 flex-col gap-0.5 border-t pt-1.5">
        {privacyMode ? (
          <NavRow
            collapsed={rail}
            icon={ShieldCheck}
            label={t`Privacy Mode is on`}
            onClick={() =>
              openDestination({ type: "settings", state: { tab: "privacy" } })
            }
          />
        ) : null}
        <NavRow
          collapsed={rail}
          icon={Trash}
          label={t`Trash`}
          active={active === "trash"}
          onClick={() => openDestination({ type: "trash" })}
        />
        <NavRow
          collapsed={rail}
          icon={Gear}
          label={t`Settings`}
          active={active === "settings"}
          onClick={() => openDestination({ type: "settings" })}
        />
      </div>
    </aside>
  );
}

function SidebarToggle() {
  const { t } = useLingui();
  const { leftsidebar } = useShell();
  return (
    <IconButton
      label={leftsidebar.expanded ? t`Hide sidebar` : t`Show sidebar`}
      onClick={leftsidebar.toggleExpanded}
    >
      {leftsidebar.expanded ? (
        <SidebarSimple size={16} />
      ) : (
        <Sidebar size={16} />
      )}
    </IconButton>
  );
}

function useActiveDestination(): string | null {
  const type = useTabs((state) => state.currentTab?.type ?? null);
  const inFolder = useSidebarNotes((state) => state.folderFilter !== null);
  const home = useHomeScreen();
  switch (type) {
    case "empty":
      return home;
    case "sessions":
      return inFolder ? null : "notes";
    case "tag":
      return "notes";
    case "humans":
    case "organizations":
      return "contacts";
    default:
      return type;
  }
}
