import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { useState } from "react";

import type { VocabularyEntry } from "@anlg/plugin-dictation";
import { Sparkle } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";

import { mergeDictionary } from "./csv";
import {
  loadRecentMeetingTranscripts,
  type MeetingTerm,
  suggestMeetingTerms,
} from "./meeting-terms";

import { useLanguageModel } from "~/ai/hooks";
import { parseSuggestions, settleSuggestion } from "~/dictation/learning";
import { getStoredSettingValues } from "~/settings/queries";
import { resolveConfigValue } from "~/shared/config";

/**
 * Terms the selected AI model finds in the latest meetings' transcripts, with
 * the spellings they were transcribed as, each added with one click.
 */
export function DictionaryMeetingSuggestions({
  entries,
  onSave,
}: {
  entries: VocabularyEntry[];
  onSave: (entries: VocabularyEntry[]) => void;
}) {
  const { t } = useLingui();
  const model = useLanguageModel();
  const [settled, setSettled] = useState<string[]>([]);
  const find = useMutation({
    mutationFn: async () => {
      if (!model) throw new Error("Language model needed");
      const transcripts = await loadRecentMeetingTranscripts();
      if (transcripts.length === 0) return null;
      const dismissed = parseSuggestions(
        resolveConfigValue(
          "dictation_dictionary_suggestions",
          await getStoredSettingValues(),
        ),
      ).dismissed;
      return suggestMeetingTerms({ model, transcripts, entries, dismissed });
    },
    onMutate: () => setSettled([]),
  });
  const pending = (find.data ?? []).filter(
    (found) => !settled.includes(found.term),
  );
  const add = (found: MeetingTerm[]) => {
    onSave(mergeDictionary(entries, found).entries);
    setSettled((current) => [...current, ...found.map((item) => item.term)]);
  };
  const dismiss = (term: string) => {
    setSettled((current) => [...current, term]);
    void settleSuggestion(term).catch((error: unknown) => {
      console.error("[dictionary] suggestion was not settled", error);
    });
  };

  return (
    <section className="flex flex-col gap-3">
      <div>
        <h3 className="text-sm font-medium">
          <Trans>Suggested from your meetings</Trans>
        </h3>
        <p className="text-muted-foreground text-xs">
          <Trans>
            Your AI model reads the transcripts of your last five meetings and
            proposes names and jargon to add, with the spellings they were
            transcribed as.
          </Trans>
        </p>
      </div>
      <div className="flex items-center gap-2">
        <Button
          type="button"
          variant="outline"
          size="sm"
          disabled={!model || find.isPending}
          onClick={() => find.mutate()}
        >
          <Sparkle className="size-3.5" aria-hidden="true" />
          {find.isPending ? (
            <Trans>Reading meetings…</Trans>
          ) : (
            <Trans>Find terms in recent meetings</Trans>
          )}
        </Button>
        {pending.length > 1 && (
          <Button
            type="button"
            variant="ghost"
            size="sm"
            onClick={() => add(pending)}
          >
            <Trans>Add all</Trans>
          </Button>
        )}
      </div>
      {!model && (
        <p className="text-muted-foreground text-xs">
          <Trans>
            Set up an AI model in Settings › Intelligence to find terms.
          </Trans>
        </p>
      )}
      {find.isError && (
        <p role="alert" className="text-destructive text-xs">
          <Trans>The meetings could not be read for terms. Try again.</Trans>
        </p>
      )}
      {find.isSuccess && (find.data === null || pending.length === 0) && (
        <p role="status" className="text-muted-foreground text-xs">
          {find.data === null ? (
            <Trans>No meeting has a transcript yet.</Trans>
          ) : (
            <Trans>No new terms found.</Trans>
          )}
        </p>
      )}
      {pending.length > 0 && (
        <div className="bg-card shadow-raised divide-border-muted divide-y overflow-hidden rounded-lg">
          {pending.map((found) => {
            const term = found.term;
            const heard = found.soundsLike.join(", ");
            return (
              <div
                key={term}
                className="flex min-h-12 items-center justify-between gap-3 py-3 pr-3 pl-4"
              >
                <span className="flex min-w-0 flex-col text-sm">
                  <span className="truncate">{term}</span>
                  {heard && (
                    <span className="text-muted-foreground truncate text-xs">
                      {found.listed ? (
                        <Trans>Also misheard as: {heard}</Trans>
                      ) : (
                        <Trans>Misheard as: {heard}</Trans>
                      )}
                    </span>
                  )}
                </span>
                <div className="flex items-center gap-1">
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    onClick={() => add([found])}
                    aria-label={t`Add ${term}`}
                  >
                    <Trans>Add</Trans>
                  </Button>
                  <Button
                    type="button"
                    variant="ghost"
                    size="sm"
                    onClick={() => dismiss(term)}
                    aria-label={t`Dismiss ${term}`}
                  >
                    <Trans>Dismiss</Trans>
                  </Button>
                </div>
              </div>
            );
          })}
        </div>
      )}
    </section>
  );
}
