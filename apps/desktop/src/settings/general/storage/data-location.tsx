import { Trans } from "@lingui/react/macro";
import { useQuery } from "@tanstack/react-query";
import { dirname, homeDir } from "@tauri-apps/api/path";
import type { ReactNode } from "react";

import { commands as openerCommands } from "@anlg/plugin-opener2";
import { commands as settingsCommands } from "@anlg/plugin-settings";
import { FolderSimple } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";

import { displayPath } from "./path-utils";

import { liveQueryClient } from "~/db";

function FolderLocationRow({
  title,
  path,
  home,
  disabled,
}: {
  title: ReactNode;
  path: string | undefined;
  home: string | undefined;
  disabled: boolean;
}) {
  const open = () => {
    if (path) void openerCommands.openPath(path, null);
  };

  return (
    <div className="grid grid-cols-[minmax(0,1fr)_9rem] items-center gap-3">
      <button
        type="button"
        className="hover:bg-muted/40 flex min-w-0 items-center gap-2 rounded-lg px-2 py-2 text-left transition-colors"
        disabled={disabled}
        onClick={open}
      >
        <FolderSimple className="text-muted-foreground size-4 shrink-0" />
        <div className="min-w-0">
          <p className="text-sm font-medium">{title}</p>
          <p className="text-muted-foreground truncate text-xs" title={path}>
            {displayPath(path, home)}
          </p>
        </div>
      </button>
      <Button
        type="button"
        variant="outline"
        className="h-9 w-full justify-center"
        disabled={disabled}
        onClick={open}
      >
        <Trans>Open folder</Trans>
      </Button>
    </div>
  );
}

export function DataLocationRow() {
  const { data: home } = useQuery({ queryKey: ["home-dir"], queryFn: homeDir });
  const dataDir = useQuery({
    queryKey: ["vault-base"],
    queryFn: async () => {
      const result = await settingsCommands.vaultBase();
      if (result.status === "error") throw new Error(result.error);
      return result.data;
    },
  });
  // Nightly opens stable's database while keeping its own data folder, so ask
  // SQLite where the open database file is instead of assuming.
  const databaseDir = useQuery({
    queryKey: ["database-dir"],
    queryFn: async () => {
      const rows = await liveQueryClient.execute<{
        name: string;
        file: string;
      }>("PRAGMA database_list");
      const file = rows.find((row) => row.name === "main")?.file;
      return file ? await dirname(file) : null;
    },
  });
  const path = dataDir.data;
  const databasePath = databaseDir.data ?? undefined;
  const showSeparateDatabase = Boolean(
    path && databasePath && databasePath !== path,
  );

  return (
    <div className="flex flex-col gap-3">
      <FolderLocationRow
        title={<Trans>Data location</Trans>}
        path={path}
        home={home}
        disabled={!path}
      />
      {showSeparateDatabase && (
        <FolderLocationRow
          title={<Trans>Notes database</Trans>}
          path={databasePath}
          home={home}
          disabled={false}
        />
      )}
      {dataDir.error && (
        <p role="alert" className="text-danger px-2 text-xs">
          <Trans>Could not load the data folder</Trans>
        </p>
      )}
    </div>
  );
}
