import { Plural, Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { save } from "@tauri-apps/plugin-dialog";
import { type ReactNode, useRef } from "react";

import { commands as fs2Commands } from "@anlg/plugin-fs2";
import { DownloadSimple, UploadSimple } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";

import { CsvImportError, type ImportSummary, readImportFile } from "./csv";

/**
 * Import… and Export… for one list as a CSV file. A picked file is read,
 * merged into a preview of what it adds, and saved only once confirmed.
 */
export function CsvFileActions({
  fileName,
  count,
  render,
  preview,
  noun,
  hint,
}: {
  fileName: string;
  count: number;
  render: () => string;
  preview: (text: string) => { summary: ImportSummary; apply: () => void };
  noun: "term" | "replacement";
  hint?: ReactNode;
}) {
  const input = useRef<HTMLInputElement>(null);
  const importFile = useMutation({
    mutationFn: async (file: File) => preview(await readImportFile(file)),
  });
  const apply = useMutation({
    mutationFn: async (pending: { apply: () => void; added: number }) => {
      pending.apply();
      return pending.added;
    },
    onSuccess: () => importFile.reset(),
  });
  const exportFile = useMutation({
    mutationFn: async () => {
      const path = await save({
        defaultPath: fileName,
        filters: [{ name: "CSV", extensions: ["csv"] }],
      });
      if (!path) return null;
      const result = await fs2Commands.writeTextFile(path, render());
      if (result.status === "error") throw new Error(result.error);
      return count;
    },
  });
  const pending = importFile.data;
  const nothingNew =
    pending &&
    pending.summary.added.length === 0 &&
    pending.summary.updated.length === 0;

  return (
    <div className="flex flex-col gap-2">
      <div className="flex items-center gap-2">
        <Button
          type="button"
          variant="outline"
          size="sm"
          onClick={() => {
            apply.reset();
            exportFile.reset();
            input.current?.click();
          }}
        >
          <UploadSimple className="size-3.5" aria-hidden="true" />
          <Trans>Import…</Trans>
        </Button>
        <Button
          type="button"
          variant="outline"
          size="sm"
          disabled={count === 0 || exportFile.isPending}
          onClick={() => {
            apply.reset();
            importFile.reset();
            exportFile.mutate();
          }}
        >
          <DownloadSimple className="size-3.5" aria-hidden="true" />
          <Trans>Export…</Trans>
        </Button>
        <input
          ref={input}
          type="file"
          accept=".csv,.txt,.xml,text/csv,text/plain,text/xml"
          className="hidden"
          data-testid={`${noun}-csv-input`}
          onChange={(event) => {
            const file = event.currentTarget.files?.[0];
            event.currentTarget.value = "";
            if (file) importFile.mutate(file);
          }}
        />
      </div>
      {hint && <p className="text-muted-foreground text-xs">{hint}</p>}
      {importFile.isError && (
        <p role="alert" className="text-destructive text-xs">
          <ImportErrorMessage error={importFile.error} />
        </p>
      )}
      {pending && nothingNew && (
        <p role="status" className="text-muted-foreground text-xs">
          {pending.summary.skipped > 0 ? (
            <Trans>Nothing in that file fits within the limits.</Trans>
          ) : (
            <Trans>Nothing new in that file.</Trans>
          )}
        </p>
      )}
      {pending && !nothingNew && (
        <ImportPreview
          summary={pending.summary}
          noun={noun}
          onConfirm={() =>
            apply.mutate({
              apply: pending.apply,
              added: pending.summary.added.length,
            })
          }
          onCancel={() => importFile.reset()}
        />
      )}
      {apply.isSuccess && (
        <p role="status" className="text-muted-foreground text-xs">
          <Trans>Imported.</Trans>
        </p>
      )}
      {exportFile.isError && (
        <p role="alert" className="text-destructive text-xs">
          <ExportErrorMessage error={exportFile.error} />
        </p>
      )}
      {exportFile.data != null && (
        <p role="status" className="text-muted-foreground text-xs">
          {noun === "term" ? (
            <Plural
              value={exportFile.data}
              one="Exported # term."
              other="Exported # terms."
            />
          ) : (
            <Plural
              value={exportFile.data}
              one="Exported # replacement."
              other="Exported # replacements."
            />
          )}
        </p>
      )}
    </div>
  );
}

function ImportPreview({
  summary,
  noun,
  onConfirm,
  onCancel,
}: {
  summary: ImportSummary;
  noun: "term" | "replacement";
  onConfirm: () => void;
  onCancel: () => void;
}) {
  const { t } = useLingui();
  const added = summary.added.length;
  const updated = summary.updated.length;
  const skipped = summary.skipped;
  const shown = summary.added.slice(0, 8).join(", ");

  return (
    <div
      role="group"
      aria-label={t`Import preview`}
      className="bg-card shadow-raised flex flex-col gap-2 rounded-lg px-4 py-3"
    >
      <p className="text-sm">
        {noun === "term" ? (
          <Trans>
            New terms: {added}. Terms with new spellings: {updated}.
          </Trans>
        ) : (
          <Trans>
            New replacements: {added}. Changed replacements: {updated}.
          </Trans>
        )}
        {skipped > 0 && (
          <>
            {" "}
            <Trans>Skipped for the limits: {skipped}.</Trans>
          </>
        )}
      </p>
      {shown && (
        <p className="text-muted-foreground truncate text-xs">
          {added > 8 ? t`${shown}, and more` : shown}
        </p>
      )}
      <div className="flex items-center gap-2">
        <Button type="button" size="sm" onClick={onConfirm}>
          <Trans>Import</Trans>
        </Button>
        <Button type="button" variant="ghost" size="sm" onClick={onCancel}>
          <Trans>Cancel</Trans>
        </Button>
      </div>
    </div>
  );
}

function ImportErrorMessage({ error }: { error: Error }) {
  const reason = error instanceof CsvImportError ? error.reason : null;
  if (reason === "tooLarge") {
    return <Trans>That file is larger than 4 MB.</Trans>;
  }
  if (reason === "notText") {
    return <Trans>That file isn't text.</Trans>;
  }
  if (reason === "unclosedQuote") {
    return <Trans>That file ends inside a quoted field.</Trans>;
  }
  const message = error.message;
  return <Trans>That file could not be read: {message}</Trans>;
}

function ExportErrorMessage({ error }: { error: Error }) {
  const message = error.message;
  return <Trans>The file could not be saved: {message}</Trans>;
}
