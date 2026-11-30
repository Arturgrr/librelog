import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQuery } from "@tanstack/react-query";
import { homeDir } from "@tauri-apps/api/path";
import { open as selectFolder } from "@tauri-apps/plugin-dialog";

import { FolderSimple } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { Input } from "@anlg/ui/components/ui/input";

import { displayPath } from "./storage/path-utils";

import { useFolderPaths } from "~/session/queries/folders";
import { useSetSettingValues } from "~/settings/queries";
import { SettingRow, SettingSwitchRow } from "~/settings/setting-row";
import { useConfigValues } from "~/shared/config";
import { watchedFolderQueryKey } from "~/stt/watched-folder";

export function WatchedFolderSettings() {
  const { t } = useLingui();
  const values = useConfigValues([
    "watched_folder_enabled",
    "watched_folder_path",
    "watched_folder_extensions",
    "watched_folder_destination",
  ] as const);
  const setSettingValues = useSetSettingValues();
  const folders = useFolderPaths();
  const { data: home } = useQuery({ queryKey: ["home-dir"], queryFn: homeDir });
  const path = values.watched_folder_path;
  // The worker's scan, read here for its error.
  const scan = useQuery({
    queryKey: watchedFolderQueryKey(
      path,
      values.watched_folder_extensions,
      values.watched_folder_destination,
    ),
    queryFn: () => Promise.resolve(0),
    enabled: false,
  });
  const choose = useMutation({
    mutationFn: async () => {
      const selected = await selectFolder({
        title: t`Choose the folder to watch`,
        directory: true,
        multiple: false,
        defaultPath: path || undefined,
      });
      if (typeof selected === "string" && selected !== path) {
        setSettingValues({
          watched_folder_path: selected,
          watched_folder_enabled: true,
        });
      }
    },
  });

  return (
    <div className="flex flex-col gap-3">
      <SettingSwitchRow
        id="watched-folder"
        title={<Trans>Transcribe audio from a folder</Trans>}
        description={
          <Trans>
            Audio files that land in the folder, such as voice memos synced from
            your phone, become new notes with a transcript and summary. Each
            file is imported once, after it stops changing.
          </Trans>
        }
        checked={values.watched_folder_enabled && path !== ""}
        onChange={(checked) => {
          if (checked && !path) {
            choose.mutate();
            return;
          }
          setSettingValues({ watched_folder_enabled: checked });
        }}
      />
      {path && (
        <div className="grid grid-cols-[minmax(0,1fr)_9rem] items-center gap-3">
          <div className="flex min-w-0 items-center gap-2 px-2">
            <FolderSimple className="text-muted-foreground size-4 shrink-0" />
            <p className="text-muted-foreground truncate text-xs" title={path}>
              {displayPath(path, home)}
            </p>
          </div>
          <Button
            type="button"
            variant="outline"
            className="h-9 w-full justify-center"
            disabled={choose.isPending}
            onClick={() => choose.mutate()}
          >
            <Trans>Choose folder</Trans>
          </Button>
        </div>
      )}
      {values.watched_folder_enabled && path && (
        <>
          <SettingRow
            title={<Trans>File types</Trans>}
            description={
              <Trans>
                Extensions to import, separated by commas: m4a, mp3, wav, ogg,
                flac, webm, aac or mp4. Leave empty for all of them.
              </Trans>
            }
          >
            {(labelProps) => (
              <Input
                {...labelProps}
                className="h-7"
                defaultValue={values.watched_folder_extensions}
                onBlur={(event) =>
                  setSettingValues({
                    watched_folder_extensions: event.target.value,
                  })
                }
              />
            )}
          </SettingRow>
          <SettingRow
            title={<Trans>Save notes in</Trans>}
            description={<Trans>The folder the new notes are filed in.</Trans>}
          >
            {(labelProps) => (
              <select
                {...labelProps}
                className="border-input bg-background h-7 w-full rounded-md border px-2 text-xs"
                value={values.watched_folder_destination}
                onChange={(event) =>
                  setSettingValues({
                    watched_folder_destination: event.target.value,
                  })
                }
              >
                <option value="">{t`No folder`}</option>
                {folders.map((folder) => (
                  <option key={folder} value={folder}>
                    {folder}
                  </option>
                ))}
              </select>
            )}
          </SettingRow>
          {scan.error && (
            <p role="alert" className="text-danger px-2 text-xs">
              <Trans>Could not import from the folder:</Trans>{" "}
              {scan.error instanceof Error
                ? scan.error.message
                : String(scan.error)}
            </p>
          )}
        </>
      )}
    </div>
  );
}
