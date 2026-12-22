import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import {
  ArrowRight,
  CaretDown,
  Check,
  Clock,
  Copy,
  DownloadSimple,
  House,
  UsersThree,
} from "@anlg/ui/components/icons";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@anlg/ui/components/ui/dropdown-menu";
import { toast } from "@anlg/ui/components/ui/toast";

import { SpaceDialogs } from "./dialogs";
import {
  backToPersonal,
  canWrite,
  downloadMissingFiles,
  missingFiles,
  moveToTeam,
  useSpaceDialog,
} from "./moving";
import { type NoteSpace, type Team, useNoteSpace, useTeams } from "./queries";
import { sendNoteNow } from "./sending";

import { useListener } from "~/stt/contexts";

/**
 * Whose a note is, next to its title: who can see it, and how to change that.
 * Hidden while this computer has no company.
 */
export function SpaceChip({ sessionId }: { sessionId: string }) {
  const { t } = useLingui();
  const space = useNoteSpace(sessionId);
  const teams = useTeams();
  if (!space || (teams.length === 0 && !space.spaceId)) return null;

  const name = !space.spaceId
    ? t`Personal`
    : (space.team?.name ?? t`A company's`);
  const Icon = space.spaceId ? UsersThree : House;
  return (
    <>
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <button
            type="button"
            data-tauri-drag-region="false"
            aria-label={t`Space: ${name}`}
            className="border-border hover:bg-hover ml-1.5 flex h-6 max-w-44 min-w-0 shrink items-center gap-1.5 rounded-sm border px-1.5 text-xs font-medium"
          >
            <Icon className="text-muted-foreground size-3.5 shrink-0" />
            <span className="truncate">{name}</span>
            {space.held && (
              <Clock
                className="text-muted-foreground size-3 shrink-0"
                aria-label={t`Waiting to be sent`}
              />
            )}
            <CaretDown className="text-muted-foreground size-3 shrink-0" />
          </button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="start" className="w-72">
          <SpaceMenu sessionId={sessionId} space={space} teams={teams} />
        </DropdownMenuContent>
      </DropdownMenu>
      <SpaceDialogs sessionId={sessionId} />
    </>
  );
}

function SpaceMenu({
  sessionId,
  space: { spaceId, team, held },
  teams,
}: {
  sessionId: string;
  space: NoteSpace;
  teams: Team[];
}) {
  const { t } = useLingui();
  const queryClient = useQueryClient();
  const ask = useSpaceDialog((state) => state.ask);
  const recording = useListener(
    (state) =>
      state.live.sessionId === sessionId && state.live.status === "active",
  );
  const onError = (error: Error) => {
    toast.error(error.message);
  };
  // While it is recorded nothing has left yet, so its place changes freely.
  const place = useMutation({
    mutationFn: async (target: Team | null) => {
      if (spaceId) await backToPersonal(sessionId);
      if (target) await moveToTeam(sessionId, target);
    },
    onSuccess: (_, target) => {
      if (!target) toast.success(t`The note is personal. Nothing was sent.`);
    },
    onError,
  });
  const send = useMutation({
    mutationFn: (target: Team) => sendNoteNow(sessionId, target.connectionId),
    onSuccess: (_, target) => toast.success(t`Sent to ${target.name}`),
    onError,
  });
  const missingKey = ["spaces", "missing-files", sessionId, team];
  const missing = useQuery({
    queryKey: missingKey,
    queryFn: () => missingFiles(sessionId, team!),
    enabled: team !== null && !held,
    retry: false,
  });
  const download = useMutation({
    mutationFn: (from: Team) => downloadMissingFiles(sessionId, from),
    onSuccess: () => {
      toast.success(t`Files downloaded`);
      void queryClient.invalidateQueries({ queryKey: missingKey });
    },
    onError,
  });
  const missingCount = missing.data?.length ?? 0;
  const writable = teams.filter(canWrite);

  return (
    <>
      <p className="text-muted-foreground px-2 py-1.5 text-xs">
        {!spaceId ? (
          <Trans>
            Only you see it. It does not use a company's server or models.
          </Trans>
        ) : !team ? (
          <Trans>
            It belongs to a company that is no longer on this computer.
          </Trans>
        ) : recording ? (
          <Trans>
            Nothing is sent while recording. Afterwards, everyone in {team.name}{" "}
            ({team.memberCount}) can see it.
          </Trans>
        ) : held ? (
          <Trans>
            Still only on this computer. It goes to {team.name} a few minutes
            after your last change.
          </Trans>
        ) : (
          <Trans>
            Everyone in {team.name} ({team.memberCount}) can see it.
          </Trans>
        )}
      </p>
      <DropdownMenuSeparator />
      {recording && (held || !spaceId) ? (
        <>
          <PlaceItem
            label={t`Personal`}
            current={!spaceId}
            onSelect={() => place.mutate(null)}
          />
          {writable.map((option) => (
            <PlaceItem
              key={option.spaceId}
              team
              label={option.name}
              current={option.spaceId === spaceId}
              onSelect={() => place.mutate(option)}
            />
          ))}
        </>
      ) : !spaceId ? (
        writable.map((option) => (
          <DropdownMenuItem
            key={option.spaceId}
            className="cursor-pointer"
            onSelect={() =>
              ask({
                kind: "move",
                sessionId,
                team: option,
                folder: option.rootFolder,
              })
            }
          >
            <ArrowRight />
            <Trans>Move to {option.name}…</Trans>
          </DropdownMenuItem>
        ))
      ) : held && team ? (
        <>
          <DropdownMenuItem
            className="cursor-pointer"
            disabled={send.isPending}
            onSelect={() => send.mutate(team)}
          >
            <ArrowRight />
            <Trans>Send now</Trans>
          </DropdownMenuItem>
          <DropdownMenuItem
            className="cursor-pointer"
            onSelect={() => place.mutate(null)}
          >
            <House />
            <Trans>Keep it personal</Trans>
          </DropdownMenuItem>
        </>
      ) : (
        <>
          {team && missingCount > 0 && (
            <DropdownMenuItem
              className="cursor-pointer"
              disabled={download.isPending}
              onSelect={() => download.mutate(team)}
            >
              <DownloadSimple />
              <Trans>Download the recording and files ({missingCount})</Trans>
            </DropdownMenuItem>
          )}
          <DropdownMenuItem
            className="cursor-pointer"
            onSelect={() => ask({ kind: "copy", sessionId, team })}
          >
            <Copy />
            <Trans>Copy to Personal…</Trans>
          </DropdownMenuItem>
        </>
      )}
    </>
  );
}

function PlaceItem({
  label,
  team = false,
  current,
  onSelect,
}: {
  label: string;
  team?: boolean;
  current: boolean;
  onSelect: () => void;
}) {
  return (
    <DropdownMenuItem
      className="cursor-pointer"
      onSelect={() => {
        if (!current) onSelect();
      }}
    >
      {team ? <UsersThree /> : <House />}
      <span className="min-w-0 flex-1 truncate">{label}</span>
      {current && <Check />}
    </DropdownMenuItem>
  );
}
