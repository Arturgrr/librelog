import { Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import { useState } from "react";

import { ArrowRight } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { Input } from "@anlg/ui/components/ui/input";

import { MAX_FROM_LENGTH } from "./csv";
import {
  addEntries,
  problem as termProblem,
  ProblemMessage as TermProblemMessage,
} from "./index";
import {
  problem as replacementProblem,
  ProblemMessage as ReplacementProblemMessage,
} from "./replacements";

import { useSetSettingValue, useSetSettingValues } from "~/settings/queries";
import { useConfigValue, useDictionaryEntries } from "~/shared/config";
import { dictionaryEntriesSettings } from "~/stt/keywords";

/**
 * Vocabulary and Fix beside a Try it result: add a word from it to the
 * Dictionary, or a replacement that writes what was wanted for what was
 * said. Adapted from Hex at 96d8ed31 (Labs › Fix results in Output); see
 * THIRD_PARTY_NOTICES.md.
 */
export function TryResultFixes({
  said,
  result,
}: {
  said: string;
  result: string;
}) {
  const [open, setOpen] = useState<"term" | "fix" | null>(null);
  const [term, setTerm] = useState("");
  const [saved, setSaved] = useState<"term" | "fix" | null>(null);
  const fixable = [...said.trim()].length <= MAX_FROM_LENGTH;

  return (
    <div className="flex flex-col gap-2">
      <div className="flex items-center gap-2">
        <Button
          type="button"
          variant="outline"
          size="sm"
          // Keeps the selection in the result, which the button offers as the term.
          onMouseDown={(event) => event.preventDefault()}
          onClick={() => {
            setTerm(selectedWord());
            setSaved(null);
            setOpen(open === "term" ? null : "term");
          }}
        >
          <Trans>Vocabulary</Trans>
        </Button>
        <Button
          type="button"
          variant="outline"
          size="sm"
          disabled={!fixable}
          onClick={() => {
            setSaved(null);
            setOpen(open === "fix" ? null : "fix");
          }}
        >
          <Trans>Fix</Trans>
        </Button>
      </div>
      {open === "term" && (
        <AddTerm
          key={term}
          term={term}
          onDone={() => {
            setOpen(null);
            setSaved("term");
          }}
        />
      )}
      {open === "fix" && (
        <AddFix
          said={said.trim()}
          result={result.trim()}
          onDone={() => {
            setOpen(null);
            setSaved("fix");
          }}
        />
      )}
      {saved && (
        <p role="status" className="text-muted-foreground text-xs">
          {saved === "term" ? (
            <Trans>Added to your Dictionary.</Trans>
          ) : (
            <Trans>Added to your replacements.</Trans>
          )}
        </p>
      )}
    </div>
  );
}

function selectedWord() {
  const selection = window.getSelection()?.toString().trim() ?? "";
  return /[\n\r]/.test(selection) ? "" : selection.replace(/\s+/g, " ");
}

function AddTerm({ term, onDone }: { term: string; onDone: () => void }) {
  const { t } = useLingui();
  const entries = useDictionaryEntries();
  const setValues = useSetSettingValues();
  const form = useForm({
    defaultValues: { term, soundsLike: "" },
    onSubmit: ({ value }) => {
      if (termProblem(entries, value, false)) return;
      setValues(
        dictionaryEntriesSettings(
          addEntries(entries, value.term, value.soundsLike),
        ),
      );
      onDone();
    },
  });

  return (
    <form
      className="flex flex-col gap-1"
      onSubmit={(event) => {
        event.preventDefault();
        event.stopPropagation();
        void form.handleSubmit();
      }}
    >
      <div className="flex items-center gap-2">
        <form.Field name="term">
          {(field) => (
            <Input
              autoFocus
              className="h-8 min-w-0 flex-1"
              aria-label={t`Spell as`}
              placeholder={t`Spell as`}
              value={field.state.value}
              onChange={(event) => field.handleChange(event.target.value)}
            />
          )}
        </form.Field>
        <form.Field name="soundsLike">
          {(field) => (
            <Input
              className="h-8 min-w-0 flex-1"
              aria-label={t`Misheard as (optional)`}
              placeholder={t`Misheard as (optional)`}
              value={field.state.value}
              onChange={(event) => field.handleChange(event.target.value)}
            />
          )}
        </form.Field>
        <form.Subscribe selector={(state) => state.values}>
          {(values) => (
            <Button
              type="submit"
              size="sm"
              disabled={
                !values.term.trim() ||
                termProblem(entries, values, false) !== null
              }
            >
              <Trans>Add</Trans>
            </Button>
          )}
        </form.Subscribe>
      </div>
      <form.Subscribe selector={(state) => state.values}>
        {(values) => (
          <TermProblemMessage problem={termProblem(entries, values, false)} />
        )}
      </form.Subscribe>
    </form>
  );
}

function AddFix({
  said,
  result,
  onDone,
}: {
  said: string;
  result: string;
  onDone: () => void;
}) {
  const { t } = useLingui();
  const replacements = useConfigValue(
    "personalization_dictionary_replacements",
  );
  const setReplacements = useSetSettingValue(
    "personalization_dictionary_replacements",
  );
  const form = useForm({
    defaultValues: { from: said, to: result },
    onSubmit: ({ value }) => {
      const next = { from: value.from.trim(), to: value.to.trim() };
      if (!next.from || !next.to) return;
      if (replacementProblem(replacements, next, null)) return;
      setReplacements(JSON.stringify([...replacements, next]));
      onDone();
    },
  });

  return (
    <form
      className="flex flex-col gap-1"
      onSubmit={(event) => {
        event.preventDefault();
        event.stopPropagation();
        void form.handleSubmit();
      }}
    >
      <p className="text-muted-foreground text-xs">
        <Trans>
          When dictation hears this, it writes your text instead. Change the
          text to what it should write.
        </Trans>
      </p>
      <div className="flex items-center gap-2">
        <form.Field name="from">
          {(field) => (
            <Input
              className="h-8 min-w-0 flex-1"
              aria-label={t`When I say`}
              value={field.state.value}
              onChange={(event) => field.handleChange(event.target.value)}
            />
          )}
        </form.Field>
        <ArrowRight
          className="text-muted-foreground size-4 shrink-0"
          aria-hidden="true"
        />
        <form.Field name="to">
          {(field) => (
            <Input
              autoFocus
              className="h-8 min-w-0 flex-1"
              aria-label={t`Write`}
              value={field.state.value}
              onChange={(event) => field.handleChange(event.target.value)}
            />
          )}
        </form.Field>
        <form.Subscribe selector={(state) => state.values}>
          {(values) => (
            <Button
              type="submit"
              size="sm"
              disabled={
                !values.from.trim() ||
                !values.to.trim() ||
                replacementProblem(replacements, values, null) !== null
              }
            >
              <Trans>Add</Trans>
            </Button>
          )}
        </form.Subscribe>
      </div>
      <form.Subscribe selector={(state) => state.values}>
        {(values) => (
          <ReplacementProblemMessage
            problem={replacementProblem(replacements, values, null)}
          />
        )}
      </form.Subscribe>
    </form>
  );
}
