import { Plural, Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { Channel } from "@tauri-apps/api/core";
import { useState } from "react";

import {
  commands as libraryCommands,
  type Failure,
  type ImportItem,
  type ImportPreview,
  type ImportProgress,
  type ImportReport,
} from "@anlg/plugin-library";
import { Button } from "@anlg/ui/components/ui/button";
import { Checkbox } from "@anlg/ui/components/ui/checkbox";
import {
  Dialog,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@anlg/ui/components/ui/dialog";
import { Input } from "@anlg/ui/components/ui/input";

import { JobProgress } from "./job-progress";

import { localizeExternalMessage } from "~/i18n/external-messages";
import { useFolderPaths } from "~/session/queries/folders";
import { GlassDialogContent } from "~/shared/ui/glass-dialog";
import { unwrap } from "~/shared/unwrap";

// More rows than this make the list slow; the search reaches the rest.
const SHOWN = 300;

export function ImportAppsDialog({
  found,
  onClose,
}: {
  found: { preview: ImportPreview; apiKey: string | null } | null;
  onClose: () => void;
}) {
  const [busy, setBusy] = useState(false);

  return (
    <Dialog
      open={found !== null}
      onOpenChange={(open) => {
        if (!open && !busy) onClose();
      }}
    >
      {found && (
        <GlassDialogContent className="max-w-[560px]">
          <ChooseMeetings
            preview={found.preview}
            apiKey={found.apiKey}
            onBusy={setBusy}
            onClose={onClose}
          />
        </GlassDialogContent>
      )}
    </Dialog>
  );
}

function ChooseMeetings({
  preview,
  apiKey,
  onBusy,
  onClose,
}: {
  preview: ImportPreview;
  apiKey: string | null;
  onBusy: (busy: boolean) => void;
  onClose: () => void;
}) {
  const { t } = useLingui();
  const folders = useFolderPaths();
  const [folder, setFolder] = useState("");
  const [query, setQuery] = useState("");
  const [progress, setProgress] = useState<ImportProgress | null>(null);
  const [chosen, setChosen] = useState(
    () =>
      new Set(
        preview.items
          .filter((item) => item.earlier === null)
          .map((item) => item.index),
      ),
  );
  const run = useMutation({
    mutationFn: async () => {
      const events = new Channel<ImportProgress>();
      events.onmessage = setProgress;
      return unwrap(
        await libraryCommands.importPreviewed(
          [...chosen].sort((a, b) => a - b),
          folder || null,
          apiKey,
          events,
        ),
      );
    },
    onMutate: () => onBusy(true),
    onSettled: () => onBusy(false),
  });

  if (run.data) {
    return <Imported report={run.data} onClose={onClose} />;
  }

  const wanted = query.trim().toLowerCase();
  const matching = preview.items.filter((item) =>
    `${item.title} ${item.folder}`.toLowerCase().includes(wanted),
  );
  const available = matching.filter((item) => item.earlier === null);
  const allChosen =
    available.length > 0 && available.every((item) => chosen.has(item.index));
  const choose = (items: ImportItem[], on: boolean) =>
    setChosen((current) => {
      const next = new Set(current);
      for (const { index } of items) {
        if (on) next.add(index);
        else next.delete(index);
      }
      return next;
    });

  return (
    <>
      <DialogHeader>
        <DialogTitle>
          <Trans>Choose what to import</Trans>
        </DialogTitle>
        <DialogDescription>
          <Plural
            value={preview.items.length}
            one="# found. It becomes a note of its own."
            other="# found. Each becomes a note of its own."
          />
          {preview.skipped > 0 && (
            <>
              {" "}
              <Plural
                value={preview.skipped}
                one="# file of another kind was left out."
                other="# files of other kinds were left out."
              />
            </>
          )}
        </DialogDescription>
      </DialogHeader>

      {preview.items.length > 0 && (
        <>
          <div className="flex items-center gap-3">
            <label className="flex shrink-0 items-center gap-2 text-xs">
              <Checkbox
                checked={allChosen}
                disabled={available.length === 0 || run.isPending}
                onCheckedChange={(checked) =>
                  choose(available, checked === true)
                }
              />
              <Trans>Select all</Trans>
            </label>
            <Input
              type="search"
              className="h-7"
              aria-label={t`Search`}
              placeholder={t`Search`}
              value={query}
              onChange={(event) => setQuery(event.target.value)}
            />
          </div>
          <ul className="flex max-h-[40vh] flex-col gap-1 overflow-y-auto">
            {matching.slice(0, SHOWN).map((item) => (
              <ItemRow
                key={item.index}
                item={item}
                checked={chosen.has(item.index)}
                disabled={run.isPending}
                onChange={(checked) => choose([item], checked)}
              />
            ))}
          </ul>
          {matching.length > SHOWN && (
            <p className="text-muted-foreground text-xs">
              <Trans>
                Showing the first {SHOWN} of {matching.length}. Search to find
                others; Select all covers every one.
              </Trans>
            </p>
          )}
          <label className="flex items-center justify-between gap-3 text-xs">
            <Trans>Put them in</Trans>
            <select
              className="border-input bg-background h-7 w-56 rounded-md border px-2 text-xs"
              value={folder}
              disabled={run.isPending}
              onChange={(event) => setFolder(event.target.value)}
            >
              <option value="">{t`Their own folders only`}</option>
              {folders.map((path) => (
                <option key={path} value={path}>
                  {path}
                </option>
              ))}
            </select>
          </label>
        </>
      )}
      <Failures failures={preview.failures} />

      {run.isPending && (
        <JobProgress
          label={t`Importing ${progress?.done ?? 0} of ${chosen.size}…`}
          done={progress?.done ?? 0}
          total={progress?.total ?? 0}
        />
      )}
      {run.error && (
        <p role="alert" className="text-danger text-xs">
          {localizeExternalMessage(run.error.message)}
        </p>
      )}

      {!run.isPending && (
        <DialogFooter>
          <Button type="button" variant="outline" size="sm" onClick={onClose}>
            <Trans>Cancel</Trans>
          </Button>
          {/* A failed run used up the list: it has to be read again. */}
          <Button
            type="button"
            size="sm"
            disabled={chosen.size === 0 || run.isError}
            onClick={() => run.mutate()}
          >
            <Trans>Import {chosen.size}</Trans>
          </Button>
        </DialogFooter>
      )}
    </>
  );
}

function ItemRow({
  item,
  checked,
  disabled,
  onChange,
}: {
  item: ImportItem;
  checked: boolean;
  disabled: boolean;
  onChange: (checked: boolean) => void;
}) {
  const { t, i18n } = useLingui();
  const details = [
    item.startedAt === null
      ? null
      : i18n.date(new Date(item.startedAt), {
          year: "numeric",
          month: "short",
          day: "numeric",
          hour: "numeric",
          minute: "2-digit",
        }),
    item.folder || null,
    item.transcript === null ? null : item.transcript ? t`Transcript` : t`Note`,
    item.earlier === "here" ? t`Already imported` : null,
    item.earlier === "inTrash" ? t`In the Trash` : null,
  ].filter(Boolean);

  return (
    <li>
      <label className="hover:bg-hover flex items-center gap-2 rounded-sm px-1 py-1">
        <Checkbox
          checked={checked}
          disabled={disabled || item.earlier !== null}
          onCheckedChange={(value) => onChange(value === true)}
        />
        <span className="min-w-0 flex-1">
          <span className="block truncate text-xs">
            {item.title || t`Untitled`}
          </span>
          <span className="text-muted-foreground block truncate text-xs">
            {details.join(" · ")}
          </span>
        </span>
      </label>
    </li>
  );
}

function Failures({ failures }: { failures: Failure[] }) {
  if (failures.length === 0) return null;
  return (
    <div role="alert" className="flex flex-col gap-1 text-xs">
      <p className="text-danger">
        <Plural
          value={failures.length}
          one="# could not be read:"
          other="# could not be read:"
        />
      </p>
      <ul className="text-muted-foreground flex max-h-[20vh] flex-col gap-1 overflow-y-auto">
        {failures.map((failure, index) => (
          <li key={index} className="break-words">
            {failure.what}: {localizeExternalMessage(failure.reason)}
          </li>
        ))}
      </ul>
    </div>
  );
}

function Imported({
  report,
  onClose,
}: {
  report: ImportReport;
  onClose: () => void;
}) {
  return (
    <>
      <DialogHeader>
        <DialogTitle>
          {report.stopped ? (
            <Trans>Import stopped</Trans>
          ) : (
            <Trans>Import finished</Trans>
          )}
        </DialogTitle>
        <DialogDescription>
          <Plural
            value={report.added}
            one="# note added."
            other="# notes added."
          />{" "}
          {report.alreadyHere > 0 && (
            <Plural
              value={report.alreadyHere}
              one="# was already here."
              other="# were already here."
            />
          )}{" "}
          {report.inTrash > 0 && (
            <Plural
              value={report.inTrash}
              one="# is in the Trash."
              other="# are in the Trash."
            />
          )}{" "}
          {report.stopped && (
            <Trans>What was added stays. Import again to add the rest.</Trans>
          )}
        </DialogDescription>
      </DialogHeader>
      <Failures failures={report.failures} />
      <DialogFooter>
        <Button type="button" size="sm" onClick={onClose}>
          <Trans>Close</Trans>
        </Button>
      </DialogFooter>
    </>
  );
}
