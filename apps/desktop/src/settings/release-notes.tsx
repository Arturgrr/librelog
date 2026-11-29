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
import { SettingsPageTitle } from "~/settings/page-title";

export function SettingsReleaseNotes() {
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
    <div className="flex flex-col gap-6">
      <div className="flex flex-wrap items-end justify-between gap-3">
        <SettingsPageTitle title={<Trans>What's new</Trans>} />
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
      {version && <ReleaseNotesBody key={version} version={version} />}
    </div>
  );
}

function ReleaseNotesBody({ version }: { version: string }) {
  const { content, loading } = useChangelogContent(version);
  return <ChangelogBody content={content} loading={loading} />;
}
