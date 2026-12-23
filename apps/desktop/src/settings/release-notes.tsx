import { Trans, useLingui } from "@lingui/react/macro";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";

import { commands as miscCommands } from "@anlg/plugin-misc";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";

import { ChangelogBody } from "~/changelog";
import { useChangelogContent } from "~/changelog/data";
import { releaseNoteVersions } from "~/changelog/source";

/** What changed in the installed version, or in another one. */
export function ReleaseNotes() {
  const { t } = useLingui();
  const device = useQuery({
    queryKey: ["device-info"],
    queryFn: async () => {
      const result = await miscCommands.getDeviceInfo(null);
      if (result.status === "error") throw new Error(result.error);
      return result.data;
    },
    staleTime: Infinity,
  });
  const installed = device.data?.appVersion;
  const [chosen, setChosen] = useState<string | null>(null);
  const versions =
    installed && !releaseNoteVersions.includes(installed)
      ? [installed, ...releaseNoteVersions]
      : releaseNoteVersions;
  const version = chosen ?? installed ?? releaseNoteVersions[0] ?? "";

  return (
    <div data-setting-id="whats-new" className="flex flex-col gap-3">
      <div className="flex flex-wrap items-end justify-between gap-3">
        <h3 className="text-sm font-medium">
          <Trans>What's new</Trans>
        </h3>
        {version && (
          <Select value={version} onValueChange={setChosen}>
            <SelectTrigger
              aria-label={t`Release notes version`}
              className="h-7 w-48"
            >
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {versions.map((option) => (
                <SelectItem key={option} value={option}>
                  {option === installed ? t`${option} (installed)` : option}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        )}
      </div>
      {version && (
        <div className="border-border max-h-96 overflow-y-auto rounded-lg border p-4">
          <ReleaseNotesBody key={version} version={version} />
        </div>
      )}
    </div>
  );
}

function ReleaseNotesBody({ version }: { version: string }) {
  const { content, loading } = useChangelogContent(version);
  return <ChangelogBody content={content} loading={loading} />;
}
