import { Trans, useLingui } from "@lingui/react/macro";

import {
  CaretDown,
  Folder,
  Gear,
  House,
  UsersThree,
} from "@anlg/ui/components/icons";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@anlg/ui/components/ui/dropdown-menu";
import { cn } from "@anlg/utils";

import { useConnections } from "./api";

import { useSidebarNotes } from "~/sidebar/note-filter";
import { teamOfFolder, useTeams } from "~/spaces/queries";
import { useTabs } from "~/store/zustand/tabs";

const STALE_MS = 5 * 60 * 1000;

type SyncState = { lastSyncAt: number | null; lastError: string | null };

function syncTone({ lastSyncAt, lastError }: SyncState) {
  if (lastError) return "bg-amber-500";
  if (lastSyncAt && Date.now() - lastSyncAt < STALE_MS) return "bg-emerald-500";
  return "bg-sky-500";
}

const SyncDot = ({ state }: { state: SyncState }) => (
  <span
    className={cn(["size-1.5 shrink-0 rounded-full", syncTone(state)])}
    title={state.lastError ?? undefined}
  />
);

/**
 * The spaces on this computer, at the top of the sidebar: the personal notes
 * and each company's, how their sync goes, and a way to see one alone.
 */
export function SpaceIndicator() {
  const { t } = useLingui();
  const { data: connections = [] } = useConnections();
  const teams = useTeams();
  const folderFilter = useSidebarNotes((state) => state.folderFilter);
  const setView = useSidebarNotes((state) => state.setView);
  const personal = connections.find((connection) => connection.spaceId);
  const current = teamOfFolder(teams, folderFilter);

  if (connections.length === 0 && teams.length === 0) return null;

  const worst: SyncState | undefined =
    [personal, ...teams].find((state) => state?.lastError) ??
    personal ??
    teams[0];
  const Icon = current ? UsersThree : teams.length > 0 ? Folder : House;
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <button
          type="button"
          className="hover:bg-hover mx-2 flex shrink-0 items-center gap-2 rounded-md px-2 py-1.5 text-left"
        >
          <Icon className="size-4 shrink-0" />
          <span className="min-w-0 flex-1 truncate text-xs font-medium">
            {current?.name ?? (teams.length > 0 ? t`All spaces` : t`Personal`)}
          </span>
          {worst && <SyncDot state={current ?? worst} />}
          <CaretDown className="text-muted-foreground size-3 shrink-0" />
        </button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="start" className="w-64">
        <DropdownMenuLabel>
          <Trans>Spaces</Trans>
        </DropdownMenuLabel>
        {teams.length > 0 && (
          <DropdownMenuItem
            className="cursor-pointer"
            onClick={() => setView("mine", null)}
          >
            <Folder />
            <Trans>All spaces</Trans>
          </DropdownMenuItem>
        )}
        <div className="flex items-center gap-2 px-2 py-1.5 text-sm">
          <House className="size-4 shrink-0" />
          <span className="flex min-w-0 flex-1 flex-col">
            <span>
              <Trans>Personal</Trans>
            </span>
            <span className="text-muted-foreground truncate text-[11px]">
              {personal
                ? t`Only you · syncs with ${personal.name}`
                : t`Only on this computer`}
            </span>
          </span>
          {personal && <SyncDot state={personal} />}
        </div>
        {teams.map((team) => (
          <DropdownMenuItem
            key={team.spaceId}
            className="cursor-pointer"
            onClick={() => setView("mine", team.rootFolder)}
          >
            <UsersThree />
            <span className="flex min-w-0 flex-1 flex-col">
              <span className="truncate">{team.name}</span>
              <span className="text-muted-foreground truncate text-[11px]">
                {team.memberCount === 1
                  ? t`1 person`
                  : t`${team.memberCount} people`}
              </span>
            </span>
            <SyncDot state={team} />
          </DropdownMenuItem>
        ))}
        <DropdownMenuSeparator />
        <DropdownMenuItem
          className="cursor-pointer"
          onClick={() =>
            useTabs
              .getState()
              .openNew({ type: "settings", state: { tab: "spaces" } })
          }
        >
          <Gear />
          <Trans>Manage spaces</Trans>
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
