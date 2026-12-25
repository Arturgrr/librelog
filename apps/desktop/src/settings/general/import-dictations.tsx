import { Plural, Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { platform } from "@tauri-apps/plugin-os";
import { type ReactNode, useRef } from "react";

import {
  commands as libraryCommands,
  type LocalApp,
} from "@anlg/plugin-library";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Dialog,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@anlg/ui/components/ui/dialog";

import { parseDictationsCsv } from "./import-dictations-csv";

import {
  importDictations,
  type OutsideDictation,
  previewDictationImport,
} from "~/dictation/history/store";
import { localizeExternalMessage } from "~/i18n/external-messages";
import {
  CsvImportError,
  mergeReplacements,
  readImportFile,
} from "~/settings/dictionary/csv";
import { useSetSettingValue } from "~/settings/queries";
import { SettingRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";
import { GlassDialogContent } from "~/shared/ui/glass-dialog";
import { unwrap } from "~/shared/unwrap";

const APPS: { app: LocalApp; name: string }[] = [
  { app: "wisprFlow", name: "Wispr Flow" },
  { app: "superwhisper", name: "Superwhisper" },
];
const VOICEINK = "VoiceInk";
// A history of years, not a word list.
const MAX_CSV_BYTES = 64 * 1024 * 1024;

/** Brings another app's dictations into the dictation history. */
export function ImportDictationsRow() {
  const { t } = useLingui();
  const input = useRef<HTMLInputElement>(null);
  const apps = platform() === "linux" ? [] : APPS;

  const find = useMutation({
    mutationFn: async ({
      source,
      read,
    }: {
      source: string;
      read: () => Promise<OutsideDictation[]>;
    }) => {
      const found = await read();
      return { source, found, plan: await previewDictationImport(found) };
    },
  });
  const run = useMutation({
    mutationFn: ({
      source,
      found,
    }: {
      source: string;
      found: OutsideDictation[];
    }) => importDictations(found, source),
    onSuccess: () => find.reset(),
  });
  const start = (source: string, read: () => Promise<OutsideDictation[]>) => {
    run.reset();
    find.mutate({ source, read });
  };
  const readCsv = async (file: File) => {
    let found: OutsideDictation[] | null;
    try {
      found = await parseDictationsCsv(
        await readImportFile(file, MAX_CSV_BYTES),
      );
    } catch (error) {
      if (!(error instanceof CsvImportError)) throw error;
      throw new Error(
        error.reason === "tooLarge"
          ? t`This file is too large.`
          : t`This isn't a CSV file.`,
      );
    }
    if (!found) {
      throw new Error(
        t`This file has no columns with the original text and the date.`,
      );
    }
    return found;
  };
  const plan = find.data?.plan;

  return (
    <>
      <SettingRow
        id="import-dictations"
        title={<Trans>Dictations from other apps</Trans>}
        description={
          apps.length > 0 ? (
            <Trans>
              Adds the text of your dictations to the dictation history, without
              their audio. Wispr Flow and Superwhisper are read from this
              computer. For VoiceInk, select your history there, export it, and
              choose the CSV file here.
            </Trans>
          ) : (
            <Trans>
              Adds the text of your dictations to the dictation history, without
              their audio. Select your history in VoiceInk, export it, and
              choose the CSV file here.
            </Trans>
          )
        }
      >
        {() => (
          <div className="flex w-full flex-col gap-2">
            {apps.map(({ app, name }) => (
              <SourceButton
                key={app}
                name={name}
                disabled={find.isPending || run.isPending}
                onClick={() =>
                  start(name, async () =>
                    unwrap(await libraryCommands.readAppDictations(app)),
                  )
                }
              />
            ))}
            <SourceButton
              name={VOICEINK}
              disabled={find.isPending || run.isPending}
              onClick={() => input.current?.click()}
            />
            <input
              ref={input}
              type="file"
              accept=".csv,text/csv"
              className="hidden"
              data-testid="dictations-csv-input"
              onChange={(event) => {
                const file = event.currentTarget.files?.[0];
                event.currentTarget.value = "";
                if (file) start(VOICEINK, () => readCsv(file));
              }}
            />
          </div>
        )}
      </SettingRow>
      <Outcome
        error={find.error}
        done={
          run.data === undefined ? null : (
            <Plural
              value={run.data}
              one="# dictation added."
              other="# dictations added."
            />
          )
        }
      />
      <ConfirmDialog
        open={!!find.data}
        title={<Trans>Import dictations from {find.data?.source ?? ""}</Trans>}
        lines={
          !plan
            ? []
            : [
                <Plural
                  value={plan.found}
                  one="# dictation found."
                  other="# dictations found."
                />,
                plan.alreadyHere > 0 && (
                  <Plural
                    value={plan.alreadyHere}
                    one="# is already in the history."
                    other="# are already in the history."
                  />
                ),
                plan.tooOld > 0 && (
                  <Plural
                    value={plan.tooOld}
                    one="# is older than the history keeps. To bring it too, first change Keep dictations for."
                    other="# are older than the history keeps. To bring them too, first change Keep dictations for."
                  />
                ),
                plan.overLimit > 0 && (
                  <Plural
                    value={plan.overLimit}
                    one="# is past the number of dictations the history keeps."
                    other="# are past the number of dictations the history keeps."
                  />
                ),
                plan.excluded > 0 && (
                  <Plural
                    value={plan.excluded}
                    one="# is from an app you keep out of the history."
                    other="# are from apps you keep out of the history."
                  />
                ),
                plan.blocked === "off" && (
                  <Trans>The dictation history is off. Turn it on first.</Trans>
                ),
                plan.blocked === "privacy" && (
                  <Trans>Privacy Mode is on. Turn it off first.</Trans>
                ),
              ]
        }
        count={plan && !plan.blocked ? plan.fresh.length : 0}
        busy={run.isPending}
        error={run.error}
        onCancel={() => {
          run.reset();
          find.reset();
        }}
        onConfirm={() => find.data && run.mutate(find.data)}
      />
    </>
  );
}

/** Brings the text replacements of macOS into the Dictionary's replacements. */
export function ImportTextReplacementsRow() {
  const replacements = useConfigValue(
    "personalization_dictionary_replacements",
  );
  const save = useSetSettingValue("personalization_dictionary_replacements");
  const find = useMutation({
    mutationFn: async () => {
      const found = unwrap(await libraryCommands.readTextReplacements());
      const known = new Set(
        replacements.map(({ from }) => from.trim().toLocaleLowerCase()),
      );
      // One already in the Dictionary keeps the text it has there.
      const fresh = found.filter(
        ({ shortcut }) => !known.has(shortcut.trim().toLocaleLowerCase()),
      );
      const merged = mergeReplacements(
        replacements,
        fresh.map(({ shortcut, phrase }) => ({ from: shortcut, to: phrase })),
      );
      return {
        found: found.length,
        alreadyHere: found.length - fresh.length,
        merged,
      };
    },
  });
  const run = useMutation({
    mutationFn: async (merged: ReturnType<typeof mergeReplacements>) => {
      save(JSON.stringify(merged.replacements));
      return merged.summary.added.length;
    },
    onSuccess: () => find.reset(),
  });
  const summary = find.data?.merged.summary;

  return (
    <>
      <SettingRow
        id="import-text-replacements"
        title={<Trans>Text replacements from macOS</Trans>}
        description={
          <Trans>
            Adds the ones in System Settings → Keyboard to the replacements of
            your Dictionary. When you dictate the shortcut, its phrase is
            written.
          </Trans>
        }
      >
        {() => (
          <Button
            type="button"
            variant="outline"
            size="sm"
            className="w-full justify-center"
            disabled={find.isPending || run.isPending}
            onClick={() => {
              run.reset();
              find.mutate();
            }}
          >
            <Trans>Import…</Trans>
          </Button>
        )}
      </SettingRow>
      <Outcome
        error={find.error}
        done={
          run.data === undefined ? null : (
            <Plural
              value={run.data}
              one="# replacement added."
              other="# replacements added."
            />
          )
        }
      />
      <ConfirmDialog
        open={!!find.data}
        title={<Trans>Import text replacements</Trans>}
        lines={
          !find.data || !summary
            ? []
            : [
                <Plural
                  value={find.data.found}
                  one="# replacement found."
                  other="# replacements found."
                />,
                find.data.alreadyHere > 0 && (
                  <Plural
                    value={find.data.alreadyHere}
                    one="# is already in the Dictionary and stays as it is."
                    other="# are already in the Dictionary and stay as they are."
                  />
                ),
                summary.skipped > 0 && (
                  <Plural
                    value={summary.skipped}
                    one="# doesn't fit within the Dictionary's limits."
                    other="# don't fit within the Dictionary's limits."
                  />
                ),
              ]
        }
        count={summary?.added.length ?? 0}
        busy={run.isPending}
        error={run.error}
        onCancel={() => find.reset()}
        onConfirm={() => find.data && run.mutate(find.data.merged)}
      />
    </>
  );
}

function SourceButton({
  name,
  disabled,
  onClick,
}: {
  name: string;
  disabled: boolean;
  onClick: () => void;
}) {
  return (
    <Button
      type="button"
      variant="outline"
      size="sm"
      className="w-full justify-center"
      disabled={disabled}
      onClick={onClick}
    >
      {name}…
    </Button>
  );
}

function Outcome({ error, done }: { error: Error | null; done: ReactNode }) {
  if (error) {
    return (
      <p role="alert" className="text-danger text-xs">
        {localizeExternalMessage(error.message)}
      </p>
    );
  }
  return done ? (
    <p role="status" className="text-muted-foreground text-xs">
      {done}
    </p>
  ) : null;
}

/** What was found and what of it would be added, before anything is. */
function ConfirmDialog({
  open,
  title,
  lines,
  count,
  busy,
  error,
  onCancel,
  onConfirm,
}: {
  open: boolean;
  title: ReactNode;
  lines: ReactNode[];
  count: number;
  busy: boolean;
  error: Error | null;
  onCancel: () => void;
  onConfirm: () => void;
}) {
  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next && !busy) onCancel();
      }}
    >
      <GlassDialogContent className="max-w-[420px]">
        <DialogHeader>
          <DialogTitle>{title}</DialogTitle>
          <DialogDescription asChild>
            <div className="flex flex-col gap-1">
              {lines.map((line, index) => line && <p key={index}>{line}</p>)}
            </div>
          </DialogDescription>
        </DialogHeader>
        {error && (
          <p role="alert" className="text-danger text-xs">
            {localizeExternalMessage(error.message)}
          </p>
        )}
        <DialogFooter>
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={busy}
            onClick={onCancel}
          >
            <Trans>Cancel</Trans>
          </Button>
          <Button
            type="button"
            size="sm"
            disabled={busy || count === 0}
            onClick={onConfirm}
          >
            <Trans>Import {count}</Trans>
          </Button>
        </DialogFooter>
      </GlassDialogContent>
    </Dialog>
  );
}
