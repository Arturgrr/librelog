import { Plural, Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { useRef } from "react";

import { commands as libraryCommands } from "@anlg/plugin-library";
import { DropdownMenuItem } from "@anlg/ui/components/ui/dropdown-menu";

import { ConfirmDialog, ImportFromMenu, Outcome } from "./import-dialog";
import { parseDictationsCsv } from "./import-dictations-csv";

import {
  importDictations,
  type OutsideDictation,
  previewDictationImport,
} from "~/dictation/history/store";
import { CsvImportError, readImportFile } from "~/settings/dictionary/csv";
import { SettingRow } from "~/settings/setting-row";
import { unwrap } from "~/shared/unwrap";

const VOICEINK = "VoiceInk";
// A history of years, not a word list.
const MAX_CSV_BYTES = 64 * 1024 * 1024;

/** Brings another app's dictations into the dictation history. */
export function ImportDictationsRow() {
  const { t } = useLingui();
  const input = useRef<HTMLInputElement>(null);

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
          <Trans>
            Adds the text of your dictations to the dictation history, without
            their audio. Librelog only reads the files these apps keep on this
            computer. VoiceInk can also export its history as a CSV file.
          </Trans>
        }
      >
        {(labelProps) => (
          <>
            <ImportFromMenu
              aria-describedby={labelProps["aria-describedby"]}
              disabled={find.isPending || run.isPending}
              onChoose={(app, name) =>
                start(name, async () =>
                  unwrap(await libraryCommands.readAppDictations(app)),
                )
              }
            >
              <DropdownMenuItem onSelect={() => input.current?.click()}>
                <Trans>CSV file from VoiceInk…</Trans>
              </DropdownMenuItem>
            </ImportFromMenu>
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
          </>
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
