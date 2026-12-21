import { Trans } from "@lingui/react/macro";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { Button } from "@anlg/ui/components/ui/button";

import {
  countSampleMeetings,
  loadSampleMeetings,
  removeSampleMeetings,
} from "./sample-meetings-data";

import { SettingRow } from "~/settings/setting-row";

const QUERY_KEY = ["sample-meetings"] as const;

export function SampleMeetingsSetting() {
  const queryClient = useQueryClient();
  const { data: count = 0, isLoading } = useQuery({
    queryKey: QUERY_KEY,
    queryFn: countSampleMeetings,
  });
  const loaded = count > 0;
  const toggle = useMutation({
    mutationFn: () => (loaded ? removeSampleMeetings() : loadSampleMeetings()),
    onSettled: () => queryClient.invalidateQueries({ queryKey: QUERY_KEY }),
  });

  return (
    <div className="flex flex-col gap-2">
      <SettingRow
        id="sample-meetings"
        title={<Trans>Sample meetings</Trans>}
        description={
          <Trans>
            Adds three example meetings, with notes, summaries and transcripts,
            to a folder named “Sample meetings”, so you can try search, chat and
            exports before recording. Removing them deletes them for good, along
            with their example people.
          </Trans>
        }
      >
        {() => (
          <Button
            type="button"
            variant="outline"
            className="h-9 w-full justify-center"
            disabled={isLoading || toggle.isPending}
            onClick={() => toggle.mutate()}
          >
            {loaded ? (
              <Trans>Remove sample meetings</Trans>
            ) : (
              <Trans>Add sample meetings</Trans>
            )}
          </Button>
        )}
      </SettingRow>
      {toggle.error && (
        <p role="alert" className="text-danger px-2 text-xs">
          {loaded ? (
            <Trans>Could not remove the sample meetings. Try again.</Trans>
          ) : (
            <Trans>Could not add the sample meetings. Try again.</Trans>
          )}
        </p>
      )}
    </div>
  );
}
