import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { commands as annotate } from "@anlg/plugin-annotate";
import { Button } from "@anlg/ui/components/ui/button";

import { openScreenRecordingSettings } from "~/annotate/system";
import { localizeExternalMessage } from "~/i18n/external-messages";
import { SettingRow } from "~/settings/setting-row";

const QUERY_KEY = ["annotate-screen-recording"];

function unwrap<T>(
  result: { status: "ok"; data: T } | { status: "error"; error: string },
): T {
  if (result.status === "error") throw new Error(result.error);
  return result.data;
}

/**
 * macOS's Screen Recording permission. Probed only by the pages that show it:
 * the check can fall back to a capture that macOS may answer with its prompt.
 */
export function useScreenRecordingAccess() {
  const queryClient = useQueryClient();
  const access = useQuery({
    queryKey: QUERY_KEY,
    queryFn: async () => unwrap(await annotate.screenRecording()),
    refetchOnWindowFocus: true,
  });
  const open = useMutation({ mutationFn: openScreenRecordingSettings });
  // macOS prompts once; after that only System Settings can allow it.
  const request = useMutation({
    mutationFn: async () => {
      if (access.data === "not_determined") {
        unwrap(await annotate.requestScreenRecording());
      } else {
        await openScreenRecordingSettings();
      }
    },
    onSettled: () => queryClient.invalidateQueries({ queryKey: QUERY_KEY }),
  });
  return { access, open, request };
}

export function ScreenRecordingPermission({ notAsked }: { notAsked: string }) {
  const { t } = useLingui();
  const { access, open } = useScreenRecordingAccess();
  const labels: Record<string, string> = {
    granted: t`Allowed`,
    denied: t`Not allowed`,
    not_determined: notAsked,
    needs_restart: t`Allowed. Quit and reopen Librelog to use it.`,
  };

  return (
    <SettingRow
      title={<Trans>Screen Recording</Trans>}
      description={
        access.data
          ? (labels[access.data] ?? access.data)
          : access.isError
            ? localizeExternalMessage(access.error.message)
            : t`Checking…`
      }
      controlWidth="content"
    >
      {() => (
        <Button
          variant="outline"
          disabled={open.isPending}
          onClick={() => open.mutate()}
        >
          <Trans>Open System Settings</Trans>
        </Button>
      )}
    </SettingRow>
  );
}
