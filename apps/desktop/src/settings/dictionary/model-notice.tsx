import { Plural, Trans } from "@lingui/react/macro";

import { useConfigValue } from "~/shared/config";
import { parseDictionaryStrength } from "~/stt/keywords";
import { dictionaryTermsRead, vocabularyUse } from "~/stt/vocabulary-use";

/** How many of `terms` the selected speech model reads, or that it reads none. */
export function DictionaryModelNotice({
  terms,
  replacements,
}: {
  terms: string[];
  replacements: string[];
}) {
  const strength = useConfigValue("personalization_dictionary_strength");
  const use = vocabularyUse(
    useConfigValue("current_stt_provider"),
    useConfigValue("current_stt_model"),
  );
  if (!use || terms.length === 0) return null;

  const read = dictionaryTermsRead({ use, terms, replacements, strength });
  const total = terms.length;
  const off = parseDictionaryStrength(strength) === "off";
  const note = off ? (
    <Trans>
      Speech-to-text doesn't hear these terms while Strength is Off. Misheard
      spellings, replacements and cleanup still use them.
    </Trans>
  ) : use.type === "none" ? (
    <Trans>
      The selected speech model doesn't use these terms when it transcribes.
      Misheard spellings, replacements and cleanup still use them.
    </Trans>
  ) : read >= total ? (
    <Plural
      value={total}
      one="The selected speech model reads this term."
      other="The selected speech model reads all # terms."
    />
  ) : use.type === "prompt" ? (
    <Trans>
      The selected speech model reads about the first {read} of {total} terms.
    </Trans>
  ) : (
    <Trans>
      The selected speech model reads {read} of {total} terms.
    </Trans>
  );

  return (
    <p role="status" className="text-muted-foreground text-xs">
      {note}
    </p>
  );
}
