import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQuery } from "@tanstack/react-query";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { useState } from "react";

import { commands as openerCommands } from "@anlg/plugin-opener2";
import { commands as tracingCommands } from "@anlg/plugin-tracing";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@anlg/ui/components/ui/dialog";

import {
  buildCrashReport,
  type SensitiveTerm,
  trimForIssue,
} from "./crash-report";
import { issueFormUrl } from "./feedback";

import { liveQueryClient } from "~/db";

type Device = { appVersion: string; osVersion: string; arch: string };

// Titles and names the log could mention, so they are removed by value and
// not only by pattern. Read locally; they never leave this computer.
async function loadSensitiveTerms(): Promise<SensitiveTerm[]> {
  const rows = await liveQueryClient.execute<{ value: string; kind: string }>(
    `
      SELECT title AS value, 'title' AS kind FROM sessions WHERE title <> ''
      UNION ALL
      SELECT name, 'name' FROM humans WHERE name <> ''
      UNION ALL
      SELECT name, 'organization' FROM organizations WHERE name <> ''
    `,
  );
  return rows.map((row) => ({
    value: row.value,
    kind: row.kind as SensitiveTerm["kind"],
  }));
}

export function CrashReportButton({ device }: { device: Device | undefined }) {
  const [open, setOpen] = useState(false);

  return (
    <>
      <Button
        variant="outline"
        disabled={!device}
        onClick={() => setOpen(true)}
      >
        <Trans>Prepare a private report</Trans>
      </Button>
      <Dialog open={open} onOpenChange={setOpen}>
        {open && device && <CrashReportContent device={device} />}
      </Dialog>
    </>
  );
}

function CrashReportContent({ device }: { device: Device }) {
  const { t } = useLingui();
  const report = useQuery({
    queryKey: ["crash-report", device.appVersion],
    gcTime: 0,
    queryFn: async () => {
      const [log, terms] = await Promise.all([
        tracingCommands.logContent(),
        loadSensitiveTerms().catch(() => []),
      ]);
      return buildCrashReport({
        device,
        log: log.status === "ok" ? log.data : null,
        terms,
      });
    },
  });
  const copy = useMutation({ mutationFn: (text: string) => writeText(text) });
  const openIssue = useMutation({
    mutationFn: async (text: string) => {
      const url = issueFormUrl("bug_report.yml", device, {
        logs: trimForIssue(text),
      });
      const result = await openerCommands.openUrl(url, null);
      if (result.status === "error") throw new Error(result.error);
    },
  });

  return (
    <DialogContent className="max-w-2xl">
      <DialogHeader>
        <DialogTitle>
          <Trans>Problem report</Trans>
        </DialogTitle>
        <DialogDescription>
          <Trans>
            Recent log lines with file paths, emails, links, keys, and the
            titles and names saved in Librelog replaced. Read it before sharing:
            nothing is sent until you submit the issue on GitHub.
          </Trans>
        </DialogDescription>
      </DialogHeader>
      {report.isError ? (
        <p role="alert" className="text-destructive text-sm">
          <Trans>Could not read the log. Try again.</Trans>
        </p>
      ) : (
        <textarea
          readOnly
          aria-label={t`Problem report`}
          value={report.data ?? t`Preparing the report…`}
          className="border-border bg-muted/30 h-72 w-full resize-none rounded-md border p-3 font-mono text-xs"
        />
      )}
      {(copy.isError || openIssue.isError) && (
        <p role="alert" className="text-destructive text-xs">
          <Trans>Librelog could not do that. Select the text to copy it.</Trans>
        </p>
      )}
      <DialogFooter>
        <Button
          variant="outline"
          disabled={!report.data}
          onClick={() => report.data && copy.mutate(report.data)}
        >
          {copy.isSuccess ? <Trans>Copied</Trans> : <Trans>Copy</Trans>}
        </Button>
        <Button
          disabled={!report.data || openIssue.isPending}
          onClick={() => report.data && openIssue.mutate(report.data)}
        >
          <Trans>Open GitHub issue</Trans>
        </Button>
      </DialogFooter>
    </DialogContent>
  );
}
