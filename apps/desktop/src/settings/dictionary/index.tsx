import { Plural, Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import { useEffect, useMemo, useRef, useState } from "react";

import type { VocabularyEntry } from "@anlg/plugin-dictation";
import {
  BookOpen,
  Check,
  Microphone,
  MinusCircle,
  PencilSimple,
  Plus,
  X,
} from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { Input } from "@anlg/ui/components/ui/input";
import { Switch } from "@anlg/ui/components/ui/switch";
import { toast } from "@anlg/ui/components/ui/toast";
import { cn } from "@anlg/utils";

import {
  mergeDictionary,
  parseDictionaryFile,
  renderDictionaryCsv,
} from "./csv";
import { takeDictionaryDraft, useDictionaryDraft } from "./draft";
import { CsvFileActions } from "./files";
import { DictionaryMeetingSuggestions } from "./meeting-suggestions";
import { DictionaryModelNotice } from "./model-notice";
import {
  type DictionaryItem,
  dictionaryItemsSettings,
  mergeDictionaryItems,
  toggleDictionaryItem,
} from "./packs";
import { DictionaryBulkAdd, DictionaryPacks, useTermUsage } from "./packs-ui";
import { DictionaryReplacements, DictionarySuggestions } from "./replacements";
import {
  DictionaryFuzzySetting,
  DictionaryInMeetingsSetting,
  DictionaryStrengthSetting,
} from "./strength";

import { parseSuggestions, settleSuggestion } from "~/dictation/learning";
import {
  startTeaching,
  stopTeaching,
  taughtSpelling,
  useTeachPronunciation,
} from "~/dictation/teach";
import { SettingsPageTitle } from "~/settings/page-title";
import { useSetSettingValue, useSetSettingValues } from "~/settings/queries";
import { useConfigValue, useDictionaryEntries } from "~/shared/config";
import {
  cleanSoundsLike,
  MAX_DICTIONARY_TERM_LENGTH,
  MAX_DICTIONARY_TERMS,
  MAX_SOUNDS_LIKE,
  normalizeKeywordList,
  parseDictionaryTermsText,
  parseSoundsLikeText,
} from "~/stt/keywords";

type Problem = "tooLong" | "full" | "tooManySpellings" | "oneTerm";

export function SettingsDictionary() {
  const active = useDictionaryEntries();
  const disabled = useConfigValue("personalization_dictionary_disabled");
  const entries = useMemo(
    () => mergeDictionaryItems(active, disabled),
    [active, disabled],
  );
  const usage = useTermUsage(entries);
  const setValues = useSetSettingValues();
  const save = (next: DictionaryItem[]) =>
    setValues(dictionaryItemsSettings(next));
  const replacements = useConfigValue(
    "personalization_dictionary_replacements",
  );
  const setReplacements = useSetSettingValue(
    "personalization_dictionary_replacements",
  );
  const suggestions = parseSuggestions(
    useConfigValue("dictation_dictionary_suggestions"),
  ).terms;
  const settle = (term: string) => {
    void settleSuggestion(term).catch((error: unknown) => {
      console.error("[dictionary] suggestion was not settled", error);
    });
  };

  return (
    <div className="flex flex-col gap-8">
      <SettingsPageTitle title={<Trans>Dictionary</Trans>} />
      <div className="flex flex-col gap-2">
        <DictionarySettings entries={entries} usage={usage} onSave={save} />
        <TaughtPronunciation entries={entries} onSave={save} />
        <DictionaryModelNotice
          terms={active.map((entry) => entry.term)}
          replacements={replacements.map((replacement) => replacement.from)}
        />
        <CsvFileActions
          noun="term"
          hint={
            <Trans>
              Import a CSV file, or the word list Dragon exports (TXT or XML).
            </Trans>
          }
          fileName="librelog-dictionary.csv"
          count={entries.length}
          render={() => renderDictionaryCsv(entries)}
          preview={(text) => {
            const merged = mergeDictionary(entries, parseDictionaryFile(text));
            return {
              summary: merged.summary,
              apply: () => save(merged.entries),
            };
          }}
        />
        <DictionaryBulkAdd entries={entries} onSave={save} />
      </div>
      <DictionaryPacks entries={entries} onSave={save} />
      <DictionaryStrengthSetting />
      <DictionaryFuzzySetting />
      <DictionaryInMeetingsSetting />
      <DictionarySuggestions
        suggestions={suggestions}
        onAdd={(term) => {
          save(addEntries(entries, term, ""));
          settle(term);
        }}
        onDismiss={settle}
      />
      <DictionaryMeetingSuggestions entries={entries} onSave={save} />
      <DictionaryReplacements
        replacements={replacements}
        onSave={setReplacements}
      />
    </div>
  );
}

export function DictionarySettings({
  entries,
  usage,
  onSave,
}: {
  entries: DictionaryItem[];
  /** How many kept dictations use each term, by its lower-case key. */
  usage?: Map<string, number>;
  onSave: (entries: DictionaryItem[]) => void;
}) {
  const { t } = useLingui();

  const form = useForm({
    defaultValues: { term: "", soundsLike: "" },
    onSubmit: ({ value }) => {
      if (problem(entries, value, false)) return;
      const next = addEntries(entries, value.term, value.soundsLike);
      if (!changed(entries, next)) return;
      onSave(next);
      form.reset();
    },
  });

  const termInput = useRef<HTMLInputElement>(null);
  const draft = useDictionaryDraft((state) => state.draft);
  useEffect(() => {
    if (!draft) return;
    takeDictionaryDraft(draft.id);
    form.setFieldValue("term", draft.term);
    termInput.current?.focus();
  }, [draft, form]);

  const removeEntry = (term: string) => {
    onSave(entries.filter((entry) => entry.term !== term));
  };

  const editEntry = (term: string, next: DictionaryItem) => {
    onSave(entries.map((entry) => (entry.term === term ? next : entry)));
  };

  const toggleEntry = (term: string, on: boolean) => {
    onSave(toggleDictionaryItem(entries, term, !on));
  };

  return (
    <form
      className="flex flex-col gap-4"
      onSubmit={(event) => {
        event.preventDefault();
        event.stopPropagation();
        void form.handleSubmit();
      }}
    >
      <div className="flex flex-col gap-1">
        <div className="flex items-end gap-2">
          <form.Field name="term">
            {(field) => (
              <label className="flex min-w-0 flex-1 flex-col gap-1">
                <span className="text-muted-foreground text-xs">
                  <Trans>Spell as</Trans>
                </span>
                <Input
                  ref={termInput}
                  className="h-8"
                  placeholder={t`Add names, jargon, or product terms to prefer`}
                  value={field.state.value}
                  onChange={(event) => field.handleChange(event.target.value)}
                  onBlur={field.handleBlur}
                />
              </label>
            )}
          </form.Field>
          <form.Field name="soundsLike">
            {(field) => (
              <label className="flex min-w-0 flex-1 flex-col gap-1">
                <span className="text-muted-foreground text-xs">
                  <Trans>Misheard as (optional)</Trans>
                </span>
                <Input
                  className="h-8"
                  placeholder={t`Spellings, separated by commas`}
                  value={field.state.value}
                  onChange={(event) => field.handleChange(event.target.value)}
                  onBlur={field.handleBlur}
                />
              </label>
            )}
          </form.Field>
          <form.Subscribe selector={(state) => state.values}>
            {(values) => (
              <Button
                type="submit"
                variant="outline"
                size="sm"
                disabled={
                  problem(entries, values, false) !== null ||
                  !changed(
                    entries,
                    addEntries(entries, values.term, values.soundsLike),
                  )
                }
              >
                <Plus className="size-3.5" aria-hidden="true" />
                <Trans>Add</Trans>
              </Button>
            )}
          </form.Subscribe>
        </div>
        <form.Subscribe selector={(state) => state.values}>
          {(values) => (
            <ProblemMessage problem={problem(entries, values, false)} />
          )}
        </form.Subscribe>
      </div>

      <form.Subscribe selector={(state) => state.values.term}>
        {(value) => {
          const visible = getVisibleEntries(entries, value);
          const hasSearch = parseDictionaryTermsText(value).length > 0;

          if (entries.length === 0) {
            return (
              <div className="bg-card shadow-raised flex min-h-40 flex-col items-center justify-center rounded-lg px-6 text-center">
                <BookOpen className="text-muted-foreground mb-3 size-5" />
                <p className="text-sm font-medium">
                  <Trans>Your dictionary is empty</Trans>
                </p>
                <p className="text-muted-foreground mt-1 max-w-sm text-xs">
                  <Trans>
                    Tip: Add teammate names, acronyms, company jargon, and
                    product terms.
                  </Trans>
                </p>
              </div>
            );
          }

          if (visible.length === 0) {
            return hasSearch ? (
              <p className="text-muted-foreground px-4 text-sm">
                <Trans>No match</Trans>
              </p>
            ) : null;
          }

          return (
            <div className="bg-card shadow-raised divide-border-muted divide-y overflow-hidden rounded-lg">
              {visible.map((entry) => (
                <DictionaryEntryRow
                  key={entry.term}
                  entry={entry}
                  entries={entries}
                  uses={usage?.get(entry.term.toLocaleLowerCase())}
                  onEdit={editEntry}
                  onToggle={toggleEntry}
                  onRemove={removeEntry}
                />
              ))}
            </div>
          );
        }}
      </form.Subscribe>
    </form>
  );
}

function DictionaryEntryRow({
  entry,
  entries,
  uses,
  onEdit,
  onToggle,
  onRemove,
}: {
  entry: DictionaryItem;
  entries: DictionaryItem[];
  uses?: number;
  onEdit: (term: string, next: DictionaryItem) => void;
  onToggle: (term: string, on: boolean) => void;
  onRemove: (term: string) => void;
}) {
  const { t } = useLingui();
  const { term } = entry;
  const spellings = entry.soundsLike ?? [];
  const teaching = useTeachPronunciation((state) => state.teaching === term);
  const [draft, setDraft] = useState<{
    term: string;
    soundsLike: string;
  } | null>(null);
  const next = draft === null ? null : getEditedEntry(entries, entry, draft);

  const saveEdit = () => {
    if (!next) return;
    onEdit(term, next);
    setDraft(null);
  };
  const onKeyDown = (event: React.KeyboardEvent) => {
    if (event.key === "Enter") {
      event.preventDefault();
      event.stopPropagation();
      saveEdit();
    }
    if (event.key === "Escape") {
      event.preventDefault();
      setDraft(null);
    }
  };

  if (draft !== null) {
    return (
      <div className="flex flex-col gap-1 py-2 pr-3 pl-4">
        <div className="flex min-h-8 items-center gap-2">
          <Input
            autoFocus
            className="h-7 min-w-0 flex-1"
            value={draft.term}
            onChange={(event) =>
              setDraft({ ...draft, term: event.target.value })
            }
            onKeyDown={onKeyDown}
            aria-label={t`Edit: ${term}`}
          />
          <Input
            className="h-7 min-w-0 flex-1"
            value={draft.soundsLike}
            onChange={(event) =>
              setDraft({ ...draft, soundsLike: event.target.value })
            }
            onKeyDown={onKeyDown}
            aria-label={t`Misheard as: ${term}`}
          />
          <Button
            type="button"
            variant="ghost"
            size="icon"
            className="text-muted-foreground hover:text-foreground size-7 shrink-0"
            onClick={saveEdit}
            disabled={!next}
            aria-label={t`Save`}
          >
            <Check className="size-4" />
          </Button>
          <Button
            type="button"
            variant="ghost"
            size="icon"
            className="text-muted-foreground hover:text-foreground size-7 shrink-0"
            onClick={() => setDraft(null)}
            aria-label={t`Cancel`}
          >
            <X className="size-4" />
          </Button>
        </div>
        <ProblemMessage problem={editProblem(draft)} />
      </div>
    );
  }

  return (
    <div className="group flex min-h-12 items-center gap-3 py-3 pr-3 pl-4">
      <Switch
        checked={!entry.disabled}
        onCheckedChange={(on) => onToggle(term, on)}
        aria-label={t`Use ${term}`}
      />
      <span
        className={cn([
          "min-w-0 flex-1 truncate text-sm",
          entry.disabled && "text-muted-foreground line-through",
        ])}
      >
        {term}
      </span>
      <span className="text-muted-foreground min-w-0 flex-1 truncate text-sm">
        {spellings.join(", ")}
      </span>
      {teaching && (
        <span className="text-primary shrink-0 text-xs" role="status">
          <Trans>Dictate the term now</Trans>
        </span>
      )}
      {uses !== undefined && (
        <span
          className="text-muted-foreground shrink-0 text-xs tabular-nums"
          title={t`Dictations in your history that use this term`}
        >
          <Plural value={uses} one="# use" other="# uses" />
        </span>
      )}
      <div className="flex items-center">
        <Button
          type="button"
          variant="ghost"
          size="icon"
          className={cn([
            "size-7 shrink-0 transition-opacity focus-visible:opacity-100",
            teaching
              ? "text-primary"
              : "text-muted-foreground hover:text-foreground opacity-0 group-hover:opacity-100",
          ])}
          onClick={() => (teaching ? stopTeaching() : startTeaching(term))}
          aria-pressed={teaching}
          aria-label={t`Teach pronunciation: ${term}`}
          title={t`Dictate the term once, and what your speech model writes for it is kept as a misheard spelling`}
        >
          <Microphone className="size-4" />
        </Button>
        <Button
          type="button"
          variant="ghost"
          size="icon"
          className="text-muted-foreground hover:text-foreground size-7 shrink-0 opacity-0 transition-opacity group-hover:opacity-100 focus-visible:opacity-100"
          onClick={() => setDraft({ term, soundsLike: spellings.join(", ") })}
          aria-label={t`Edit: ${term}`}
        >
          <PencilSimple className="size-4" />
        </Button>
        <Button
          type="button"
          variant="ghost"
          size="icon"
          className="text-muted-foreground hover:text-foreground size-7 shrink-0 opacity-0 transition-opacity group-hover:opacity-100 focus-visible:opacity-100"
          onClick={() => onRemove(term)}
          aria-label={t`Remove ${term}`}
        >
          <MinusCircle className="size-4" />
        </Button>
      </div>
    </div>
  );
}

/**
 * Keeps what the speech model wrote while you taught a term how you say it
 * as one of the term's misheard spellings.
 */
function TaughtPronunciation({
  entries,
  onSave,
}: {
  entries: DictionaryItem[];
  onSave: (entries: DictionaryItem[]) => void;
}) {
  const { t } = useLingui();
  const heard = useTeachPronunciation((state) => state.heard);

  useEffect(() => {
    if (!heard) return;
    useTeachPronunciation.setState({ heard: null });
    const entry = entries.find((item) => item.term === heard.term);
    if (!entry) return;
    const spelling = taughtSpelling(heard.term, heard.text);
    const spellings = entry.soundsLike ?? [];
    if (!spelling) {
      toast.info(t`Your speech model already writes ${heard.term} correctly`);
      return;
    }
    if (
      spellings.some(
        (known) => known.toLocaleLowerCase() === spelling.toLocaleLowerCase(),
      )
    ) {
      toast.info(
        t`${spelling} is already a misheard spelling of ${heard.term}`,
      );
      return;
    }
    const soundsLike = cleanSoundsLike(entry.term, [...spellings, spelling]);
    if (soundsLike.length === spellings.length) {
      toast.error(t`${heard.term} can't hold another misheard spelling`);
      return;
    }
    onSave(
      entries.map((item) =>
        item.term === entry.term ? { ...item, soundsLike } : item,
      ),
    );
    toast.success(t`${spelling} will now be written as ${heard.term}`);
  }, [heard, entries, onSave, t]);

  return null;
}

export function ProblemMessage({ problem }: { problem: Problem | null }) {
  if (!problem) return null;
  return (
    <p role="alert" className="text-destructive text-xs">
      {problem === "tooLong" ? (
        <Trans>Terms and spellings can be at most 64 characters.</Trans>
      ) : problem === "full" ? (
        <Trans>You can keep up to 500 terms.</Trans>
      ) : problem === "tooManySpellings" ? (
        <Trans>A term can have up to 16 misheard spellings.</Trans>
      ) : (
        <Trans>Add misheard spellings to one term at a time.</Trans>
      )}
    </p>
  );
}

/** `entries` with the typed terms added, or the typed spellings added to the one term typed. */
export function addEntries(
  entries: DictionaryItem[],
  termText: string,
  soundsLikeText: string,
): DictionaryItem[] {
  const terms = parseDictionaryTermsText(termText);
  const spellings = parseSoundsLikeText(soundsLikeText);
  if (terms.length !== 1 && spellings.length > 0) return entries;
  let next = entries;
  for (const term of terms) {
    const existing = next.find((entry) => same(entry.term, term));
    next = existing
      ? next.map((entry) =>
          entry === existing
            ? {
                ...entry,
                soundsLike: cleanSoundsLike(entry.term, [
                  ...(entry.soundsLike ?? []),
                  ...spellings,
                ]),
              }
            : entry,
        )
      : [...next, { term, soundsLike: cleanSoundsLike(term, spellings) }];
  }
  return next;
}

/** Why the typed terms and spellings can't be added, if they can't. */
export function problem(
  entries: DictionaryItem[],
  value: { term: string; soundsLike: string },
  editing: boolean,
): Problem | null {
  const terms = parseDictionaryTermsText(value.term);
  const spellings = parseSoundsLikeText(value.soundsLike);
  if (
    [...terms, ...spellings].some(
      (text) => [...text].length > MAX_DICTIONARY_TERM_LENGTH,
    )
  ) {
    return "tooLong";
  }
  if (!editing && terms.length > 1 && spellings.length > 0) return "oneTerm";
  const added = terms.filter(
    (term) => !entries.some((entry) => same(entry.term, term)),
  );
  if (!editing && entries.length + added.length > MAX_DICTIONARY_TERMS) {
    return "full";
  }
  const existing = editing
    ? []
    : (entries.find((entry) => terms.length === 1 && same(entry.term, terms[0]))
        ?.soundsLike ?? []);
  const spelled = new Set(
    [...existing, ...spellings].map((spelling) => spelling.toLocaleLowerCase()),
  );
  if (spelled.size > MAX_SOUNDS_LIKE) return "tooManySpellings";
  return null;
}

function editProblem(draft: { term: string; soundsLike: string }) {
  return problem([], draft, true);
}

function getEditedEntry(
  entries: DictionaryItem[],
  current: DictionaryItem,
  draft: { term: string; soundsLike: string },
): DictionaryItem | null {
  const [term] = normalizeKeywordList([draft.term]);
  if (!term || editProblem(draft)) return null;
  const soundsLike = cleanSoundsLike(
    term,
    parseSoundsLikeText(draft.soundsLike),
  );
  const isDuplicate = entries.some(
    (entry) => entry !== current && same(entry.term, term),
  );
  if (isDuplicate) return null;
  const next = { ...current, term, soundsLike };
  return changed([current], [next]) ? next : null;
}

function changed(before: VocabularyEntry[], after: VocabularyEntry[]) {
  return JSON.stringify(before) !== JSON.stringify(after);
}

function same(left: string, right: string) {
  return left.toLocaleLowerCase() === right.toLocaleLowerCase();
}

function getVisibleEntries(
  entries: DictionaryItem[],
  value: string,
): DictionaryItem[] {
  const queries = parseDictionaryTermsText(value).map((term) =>
    term.toLocaleLowerCase(),
  );
  if (queries.length === 0) {
    return entries;
  }

  return entries.filter(({ term }) => {
    const key = term.toLocaleLowerCase();
    return queries.some((query) => key.includes(query) || query.includes(key));
  });
}
