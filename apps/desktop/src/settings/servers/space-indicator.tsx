import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { ask } from "@tauri-apps/plugin-dialog";

import { commands, type Connection } from "@anlg/plugin-server";
import {
  CaretDown,
  Desktop,
  House,
  LockKey,
  Plus,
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
import { toast } from "@anlg/ui/components/ui/toast";
import { cn } from "@anlg/utils";

import { CONNECTIONS_KEY, unwrap } from "./api";
import { useAllSpaces } from "./spaces";

import { useTabs } from "~/store/zustand/tabs";

const STALE_MS = 5 * 60 * 1000;

function syncTone(connection: Connection) {
  if (connection.lastError) return "bg-amber-500";
  if (connection.lastSyncAt && Date.now() - connection.lastSyncAt < STALE_MS)
    return "bg-emerald-500";
  return "bg-sky-500";
}

/** Which space this computer's notes sync with, at the top of the sidebar. */
export function SpaceIndicator() {
  const { t } = useLingui();
  const queryClient = useQueryClient();
  const { connections, spaces } = useAllSpaces();
  const current = spaces.find(
    ({ connection, space }) => connection.spaceId === space.id,
  );
  const openSpaces = () =>
    useTabs.getState().openNew({ type: "settings", state: { tab: "spaces" } });
  const bind = useMutation({
    mutationFn: async (target: {
      connectionId: string;
      spaceId: string | null;
    }) => {
      const bound = await unwrap(
        await commands.bindSpace(target.connectionId, target.spaceId, null),
      );
      if (bound.newRecoveryKey) openSpaces();
      if (target.spaceId)
        await unwrap(await commands.syncNow(target.connectionId));
    },
    onSuccess: () =>
      queryClient.invalidateQueries({ queryKey: CONNECTIONS_KEY }),
    onError: (error) => toast.error(error.message),
  });

  if (connections.length === 0) return null;

  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <button
          type="button"
          className="hover:bg-hover mx-2 flex shrink-0 items-center gap-2 rounded-md px-2 py-1.5 text-left"
        >
          {current ? (
            current.space.memberCount > 1 ? (
              <UsersThree className="size-4 shrink-0" />
            ) : (
              <House className="size-4 shrink-0" />
            )
          ) : (
            <Desktop className="size-4 shrink-0" />
          )}
          <span className="flex min-w-0 flex-1 flex-col">
            <span className="truncate text-xs font-medium">
              {current?.space.name ?? t`Only on this computer`}
            </span>
            <span className="text-muted-foreground flex items-center gap-1 truncate text-[11px]">
              {current ? current.connection.name : t`No server`}
              {current?.space.encrypted && <LockKey className="size-3" />}
            </span>
          </span>
          {current && (
            <span
              className={cn([
                "size-1.5 shrink-0 rounded-full",
                syncTone(current.connection),
              ])}
            />
          )}
          <CaretDown className="text-muted-foreground size-3 shrink-0" />
        </button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="start" className="w-64">
        <DropdownMenuLabel>
          <Trans>Spaces</Trans>
        </DropdownMenuLabel>
        {spaces.map(({ connection, space }) => {
          const synced = connection.spaceId === space.id;
          return (
            <DropdownMenuItem
              key={space.id}
              className="cursor-pointer"
              disabled={bind.isPending}
              onClick={async () => {
                if (synced) return;
                if (
                  await ask(
                    t`Sync this computer's notes with ${space.name} on ${connection.name}? Notes here are sent to that space.`,
                  )
                )
                  bind.mutate({
                    connectionId: connection.id,
                    spaceId: space.id,
                  });
              }}
            >
              {space.memberCount > 1 ? <UsersThree /> : <House />}
              <span className="flex min-w-0 flex-1 flex-col">
                <span className="truncate">{space.name}</span>
                <span className="text-muted-foreground truncate text-[11px]">
                  {connection.name} ·{" "}
                  {space.encrypted ? t`encrypted` : t`not encrypted`}
                </span>
              </span>
              {synced && (
                <span
                  className={cn([
                    "size-1.5 rounded-full",
                    syncTone(connection),
                  ])}
                />
              )}
            </DropdownMenuItem>
          );
        })}
        <DropdownMenuItem
          className="cursor-pointer"
          disabled={!current || bind.isPending}
          onClick={() =>
            current &&
            bind.mutate({ connectionId: current.connection.id, spaceId: null })
          }
        >
          <Desktop />
          <span className="flex flex-col">
            <span>
              <Trans>Only on this computer</Trans>
            </span>
            <span className="text-muted-foreground text-[11px]">
              <Trans>Stop syncing</Trans>
            </span>
          </span>
        </DropdownMenuItem>
        <DropdownMenuSeparator />
        <DropdownMenuItem className="cursor-pointer" onClick={openSpaces}>
          <Plus />
          <span>
            <Trans>New space</Trans>
          </span>
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
