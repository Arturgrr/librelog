import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { save } from "@tauri-apps/plugin-dialog";

import { commands as fs2Commands } from "@anlg/plugin-fs2";
import { DownloadSimple, FileXls } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";

import { buildSpreadsheet, type SpreadsheetKind } from "./spreadsheet-export";

export function SpreadsheetExportRow() {
  const { t } = useLingui();
  const exportFile = useMutation({
    mutationFn: async (kind: SpreadsheetKind) => {
      const path = await save({
        defaultPath: `librelog-${kind}.csv`,
        filters: [{ name: "CSV", extensions: ["csv"] }],
      });
      if (!path) return null;
      const { csv, count } = await buildSpreadsheet(kind);
      const result = await fs2Commands.writeTextFile(path, csv);
      if (result.status === "error") throw new Error(result.error);
      return count;
    },
  });
  const kinds: { kind: SpreadsheetKind; label: string }[] = [
    { kind: "meetings", label: t`Meetings` },
    { kind: "tasks", label: t`Tasks` },
    { kind: "dictations", label: t`Dictations` },
  ];

  return (
    <div className="flex flex-col gap-2 px-2" data-setting-id="csv-export">
      <div className="flex items-center gap-2">
        <FileXls className="text-muted-foreground size-4 shrink-0" />
        <div className="min-w-0">
          <p className="text-sm font-medium">
            <Trans>Export as a spreadsheet</Trans>
          </p>
          <p className="text-muted-foreground text-xs">
            <Trans>
              Save every meeting, task or dictation as a CSV file for Excel,
              Numbers or Google Sheets.
            </Trans>
          </p>
        </div>
      </div>
      <div className="flex flex-wrap gap-2">
        {kinds.map(({ kind, label }) => (
          <Button
            key={kind}
            type="button"
            variant="outline"
            size="sm"
            disabled={exportFile.isPending}
            onClick={() => exportFile.mutate(kind)}
          >
            <DownloadSimple className="size-3.5" aria-hidden="true" />
            {label}
          </Button>
        ))}
      </div>
      {typeof exportFile.data === "number" && (
        <p className="text-muted-foreground text-xs" role="status">
          <Trans>Saved {exportFile.data} rows.</Trans>
        </p>
      )}
      {exportFile.error && (
        <p role="alert" className="text-danger text-xs">
          <Trans>Could not save the spreadsheet.</Trans>
        </p>
      )}
    </div>
  );
}
