import { Plural, Trans } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import type { ReactNode } from "react";

import {
  commands as libraryCommands,
  type ImportedVocabulary,
} from "@anlg/plugin-library";
import { Button } from "@anlg/ui/components/ui/button";

import { ConfirmDialog, ImportFromMenu, Outcome } from "./import-dialog";

import { mergeOutsideVocabulary } from "~/settings/dictionary/csv";
import {
  dictionaryItemsSettings,
  mergeDictionaryItems,
} from "~/settings/dictionary/packs";
import { updateSettingValues } from "~/settings/queries";
import { SettingRow } from "~/settings/setting-row";
import {
  resolveConfigValue,
  resolveDictionaryEntries,
  useConfigValue,
  useDictionaryEntries,
} from "~/shared/config";
import { unwrap } from "~/shared/unwrap";

/** Brings the words another dictation app was taught into the Dictionary. */
export function ImportVocabularyRow() {
  const { start, busy, result } = useVocabularyImport();
  return (
    <>
      <SettingRow
        id="import-vocabulary"
        title={<Trans>Words and replacements from other apps</Trans>}
        description={
          <Trans>
            Adds the words you taught another dictation app, its replacements
            and its snippets to your Dictionary. What is already there stays as
            it is.
          </Trans>
        }
      >
        {(labelProps) => (
          <ImportFromMenu
            aria-describedby={labelProps["aria-describedby"]}
            disabled={busy}
            onChoose={(app, name) =>
              start(name, async () =>
                unwrap(await libraryCommands.readAppVocabulary(app)),
              )
            }
          />
        )}
      </SettingRow>
      {result}
    </>
  );
}

/** Brings the text replacements of macOS into the Dictionary's replacements. */
export function ImportTextReplacementsRow() {
  const { start, busy, result } = useVocabularyImport();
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
        {(labelProps) => (
          <Button
            type="button"
            variant="outline"
            size="sm"
            className="w-full justify-center"
            aria-describedby={labelProps["aria-describedby"]}
            disabled={busy}
            onClick={() =>
              start("macOS", async () => ({
                terms: [],
                replacements: unwrap(
                  await libraryCommands.readTextReplacements(),
                ),
              }))
            }
          >
            <Trans>Import…</Trans>
          </Button>
        )}
      </SettingRow>
      {result}
    </>
  );
}

function useVocabularyImport() {
  const active = useDictionaryEntries();
  const disabled = useConfigValue("personalization_dictionary_disabled");
  const replacements = useConfigValue(
    "personalization_dictionary_replacements",
  );
  const find = useMutation({
    mutationFn: async ({
      source,
      read,
    }: {
      source: string;
      read: () => Promise<ImportedVocabulary>;
    }) => ({
      source,
      ...mergeOutsideVocabulary(
        mergeDictionaryItems(active, disabled),
        replacements,
        await read(),
      ),
    }),
  });
  const run = useMutation({
    mutationFn: async (
      shown: Pick<
        ReturnType<typeof mergeOutsideVocabulary>,
        "newTerms" | "newReplacements"
      >,
    ) => {
      let added = 0;
      // The Dictionary may have changed since the dialog opened.
      await updateSettingValues((stored) => {
        const merged = mergeOutsideVocabulary(
          mergeDictionaryItems(
            resolveDictionaryEntries(stored),
            resolveConfigValue("personalization_dictionary_disabled", stored),
          ),
          resolveConfigValue("personalization_dictionary_replacements", stored),
          {
            terms: shown.newTerms,
            replacements: shown.newReplacements.map(({ from, to }) => ({
              shortcut: from,
              phrase: to,
            })),
          },
        );
        added = merged.newTerms.length + merged.newReplacements.length;
        return {
          ...(merged.newTerms.length > 0 &&
            dictionaryItemsSettings(merged.entries)),
          ...(merged.newReplacements.length > 0 && {
            personalization_dictionary_replacements: JSON.stringify(
              merged.replacements,
            ),
          }),
        };
      });
      return added;
    },
    onSuccess: () => find.reset(),
  });
  const found = find.data;
  const count = found
    ? found.newTerms.length + found.newReplacements.length
    : 0;

  return {
    busy: find.isPending || run.isPending,
    start: (source: string, read: () => Promise<ImportedVocabulary>) => {
      run.reset();
      find.mutate({ source, read });
    },
    result: (
      <>
        <Outcome
          error={find.error}
          done={
            run.data === undefined ? null : (
              <Plural
                value={run.data}
                one="# entry added to the Dictionary."
                other="# entries added to the Dictionary."
              />
            )
          }
        />
        <ConfirmDialog
          open={!!found}
          title={<Trans>Import from {found?.source ?? ""}</Trans>}
          lines={
            !found
              ? []
              : [
                  count === 0 && <Trans>There is nothing new to add.</Trans>,
                  found.alreadyHere > 0 && (
                    <Plural
                      value={found.alreadyHere}
                      one="# is already in the Dictionary and stays as it is."
                      other="# are already in the Dictionary and stay as they are."
                    />
                  ),
                  found.skipped > 0 && (
                    <Plural
                      value={found.skipped}
                      one="# doesn't fit within the Dictionary's limits."
                      other="# don't fit within the Dictionary's limits."
                    />
                  ),
                ]
          }
          count={count}
          busy={run.isPending}
          error={run.error}
          onCancel={() => {
            run.reset();
            find.reset();
          }}
          onConfirm={() => found && run.mutate(found)}
        >
          {found && count > 0 && (
            <div className="flex max-h-60 flex-col gap-3 overflow-y-auto text-sm">
              <Added title={<Trans>New words</Trans>} items={found.newTerms} />
              <Added
                title={<Trans>New replacements</Trans>}
                items={found.newReplacements.map(
                  ({ from, to }) => `${from} → ${to}`,
                )}
              />
            </div>
          )}
        </ConfirmDialog>
      </>
    ),
  };
}

function Added({ title, items }: { title: ReactNode; items: string[] }) {
  if (items.length === 0) return null;
  return (
    <section>
      <h4 className="text-muted-foreground mb-1 text-xs">{title}</h4>
      <ul>
        {items.map((item) => (
          <li key={item} className="truncate">
            {item}
          </li>
        ))}
      </ul>
    </section>
  );
}
