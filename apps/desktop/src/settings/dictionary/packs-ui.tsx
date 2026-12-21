import { Plural, Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import { useMemo, useState } from "react";

import { Plus } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { Textarea } from "@anlg/ui/components/ui/textarea";

import { type ImportSummary, mergeDictionary } from "./csv";
import {
  addPack,
  countTermUsage,
  DICTIONARY_PACKS,
  type DictionaryItem,
  packCoverage,
  removePack,
} from "./packs";

import { useLiveQuery } from "~/db";
import { MAX_DICTIONARY_TERMS, parseDictionaryTermsText } from "~/stt/keywords";

/**
 * How many dictations in the history use each term, by its lower-case key.
 * Read from the kept history, so it follows the history's retention.
 */
export function useTermUsage(entries: DictionaryItem[]) {
  const { data } = useLiveQuery<{ final_text: string }, string[]>({
    sql: `SELECT final_text FROM dictation_history WHERE final_text != ''`,
    params: [],
    mapRows: (rows) => rows.map((row) => row.final_text),
  });
  return useMemo(
    () => (data ? countTermUsage(entries, data) : undefined),
    [data, entries],
  );
}

/** Pastes a list of terms, one per line or separated by commas, at once. */
export function DictionaryBulkAdd({
  entries,
  onSave,
}: {
  entries: DictionaryItem[];
  onSave: (entries: DictionaryItem[]) => void;
}) {
  const { t } = useLingui();
  const [open, setOpen] = useState(false);
  const [summary, setSummary] = useState<ImportSummary | null>(null);
  const form = useForm({
    defaultValues: { text: "" },
    onSubmit: ({ value }) => {
      const merged = mergeDictionary(
        entries,
        parseDictionaryTermsText(value.text).map((term) => ({ term })),
      );
      if (merged.summary.added.length > 0) onSave(merged.entries);
      setSummary(merged.summary);
      form.reset();
    },
  });

  if (!open) {
    return (
      <Button
        type="button"
        variant="ghost"
        size="sm"
        className="self-start"
        onClick={() => {
          setSummary(null);
          setOpen(true);
        }}
      >
        <Plus className="size-3.5" aria-hidden="true" />
        <Trans>Add many terms</Trans>
      </Button>
    );
  }

  return (
    <form
      className="flex flex-col gap-2"
      onSubmit={(event) => {
        event.preventDefault();
        event.stopPropagation();
        void form.handleSubmit();
      }}
    >
      <form.Field name="text">
        {(field) => (
          <Textarea
            autoFocus
            aria-label={t`Terms to add`}
            placeholder={t`One term per line, or separated by commas`}
            value={field.state.value}
            onChange={(event) => field.handleChange(event.target.value)}
          />
        )}
      </form.Field>
      <div className="flex items-center gap-2">
        <form.Subscribe
          selector={(state) =>
            parseDictionaryTermsText(state.values.text).length
          }
        >
          {(count) => (
            <Button
              type="submit"
              variant="outline"
              size="sm"
              disabled={count === 0}
            >
              <Plural value={count} one="Add # term" other="Add # terms" />
            </Button>
          )}
        </form.Subscribe>
        <Button
          type="button"
          variant="ghost"
          size="sm"
          onClick={() => setOpen(false)}
        >
          <Trans>Done</Trans>
        </Button>
      </div>
      {summary && (
        <p role="status" className="text-muted-foreground text-xs">
          <Plural
            value={summary.added.length}
            one="Added # term."
            other="Added # terms."
          />{" "}
          {summary.skipped > 0 && (
            <Plural
              value={summary.skipped}
              one="# was skipped: too long, too short or past the limit."
              other="# were skipped: too long, too short or past the limit."
            />
          )}
        </p>
      )}
    </form>
  );
}

/** Ready-made sets of terms on one subject, added or removed in one click. */
export function DictionaryPacks({
  entries,
  onSave,
}: {
  entries: DictionaryItem[];
  onSave: (entries: DictionaryItem[]) => void;
}) {
  const { i18n } = useLingui();
  const full = entries.length >= MAX_DICTIONARY_TERMS;

  return (
    <section className="flex flex-col gap-3">
      <div>
        <h3 className="text-sm font-medium">
          <Trans>Term packs</Trans>
        </h3>
        <p className="text-muted-foreground text-xs">
          <Trans>
            Add a set of common terms on a subject in one go. Removing a pack
            keeps the terms you gave misheard spellings to.
          </Trans>
        </p>
      </div>
      <ul className="bg-card shadow-raised divide-border-muted divide-y overflow-hidden rounded-lg">
        {DICTIONARY_PACKS.map((pack) => {
          const have = packCoverage(pack, entries);
          const total = pack.terms.length;
          return (
            <li
              key={pack.id}
              className="flex min-h-12 items-center gap-3 py-2 pr-3 pl-4"
            >
              <div className="flex min-w-0 flex-1 flex-col">
                <span className="text-sm">{i18n._(pack.name)}</span>
                <span className="text-muted-foreground truncate text-xs">
                  {pack.terms.slice(0, 6).join(", ")}…
                </span>
              </div>
              <span className="text-muted-foreground shrink-0 text-xs tabular-nums">
                <Trans>
                  {have} of {total}
                </Trans>
              </span>
              {have > 0 && (
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  onClick={() => onSave(removePack(entries, pack))}
                >
                  <Trans>Remove</Trans>
                </Button>
              )}
              {have < total && (
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  disabled={full}
                  onClick={() =>
                    onSave(addPack(entries, pack, MAX_DICTIONARY_TERMS))
                  }
                >
                  <Trans>Add</Trans>
                </Button>
              )}
            </li>
          );
        })}
      </ul>
    </section>
  );
}
