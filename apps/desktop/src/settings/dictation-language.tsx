import { Trans, useLingui } from "@lingui/react/macro";

import { Button } from "@anlg/ui/components/ui/button";

import { getBaseLanguageDisplayName } from "~/settings/general/language";
import { useSetSettingValues } from "~/settings/queries";
import { SettingSwitchRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";

/**
 * Whether a dictation heard in another of the person's languages offers to
 * switch, and the language dictation was switched to, if it was.
 */
export function DictationLanguageSettings() {
  const { i18n } = useLingui();
  const suggestions = useConfigValue("dictation_language_suggestions");
  const pinned = useConfigValue("dictation_language");
  const setValues = useSetSettingValues();
  const name = pinned ? getBaseLanguageDisplayName(pinned, i18n.locale) : "";
  return (
    <div className="flex flex-col gap-3">
      <SettingSwitchRow
        id="language-suggestions"
        title={<Trans>Suggest another language</Trans>}
        description={
          <Trans>
            When a dictation sounds like another language than the one you
            dictate in, a notification offers to switch. Nothing changes until
            you choose it, and a language you close is not suggested again.
          </Trans>
        }
        checked={suggestions}
        onChange={(next) =>
          setValues({
            dictation_language_suggestions: next,
            // Turned back on, it may suggest every language again.
            ...(next ? { dictation_language_dismissed: "[]" } : {}),
          })
        }
      />
      {pinned && (
        <div className="flex items-center justify-between gap-4">
          <p className="text-muted-foreground text-xs">
            <Trans>Dictating in {name}.</Trans>
          </p>
          <Button
            type="button"
            size="sm"
            variant="ghost"
            onClick={() => setValues({ dictation_language: "" })}
          >
            <Trans>Use my spoken languages</Trans>
          </Button>
        </div>
      )}
    </div>
  );
}
