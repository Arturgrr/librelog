import { useLingui } from "@lingui/react/macro";
import { useMemo } from "react";

import { Globe } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@anlg/ui/components/ui/popover";
import { cn } from "@anlg/utils";

import {
  CORE_TRANSCRIPTION_LANGUAGE_CODES,
  getBaseLanguageDisplayName,
} from "~/settings/general/language";
import { SearchableSelect } from "~/settings/general/searchable-select";
import { useLiveLanguage } from "~/stt/live-language";

/**
 * Switches the language the meeting is transcribed in while it records,
 * and lets each side of the call have its own. The choice lasts until the
 * recording stops; Settings stay as they were.
 */
export function LiveLanguageToggle({ sessionId }: { sessionId: string }) {
  const { t, i18n } = useLingui();
  const choice = useLiveLanguage((state) => state.choice);
  const setChoice = useLiveLanguage((state) => state.setChoice);
  const current = choice?.sessionId === sessionId ? choice : null;
  const mine = current?.mine ?? "";
  const theirs = current?.theirs ?? "";

  const options = useMemo(() => {
    const languages = CORE_TRANSCRIPTION_LANGUAGE_CODES.map((code) => ({
      value: code,
      label: getBaseLanguageDisplayName(code, i18n.locale),
    })).sort((a, b) => a.label.localeCompare(b.label));
    return [{ value: "", label: t`As in Settings` }, ...languages];
  }, [i18n.locale, t]);

  const update = (next: { mine?: string; theirs?: string }) => {
    const nextMine = next.mine ?? mine;
    const nextTheirs = next.theirs ?? theirs;
    setChoice(
      nextMine || nextTheirs
        ? { sessionId, mine: nextMine, theirs: nextTheirs }
        : null,
    );
  };

  const active = Boolean(mine || theirs);
  const label = t`Meeting language`;

  return (
    <Popover>
      <PopoverTrigger asChild>
        <Button
          type="button"
          size="icon"
          variant="ghost"
          data-tauri-drag-region="false"
          aria-label={label}
          title={label}
          className={cn(["size-7 shrink-0", active && "text-primary"])}
        >
          <Globe className="size-4" />
        </Button>
      </PopoverTrigger>
      <PopoverContent align="end" className="w-72 space-y-3 p-3">
        <div className="space-y-1">
          <p className="text-xs font-medium" id="live-language-mine">
            {t`Language from now on`}
          </p>
          <SearchableSelect
            value={mine}
            onChange={(value) => update({ mine: value })}
            options={options}
            aria-labelledby="live-language-mine"
          />
        </div>
        <div className="space-y-1">
          <p className="text-xs font-medium" id="live-language-theirs">
            {t`The other side of the call speaks`}
          </p>
          <SearchableSelect
            value={theirs}
            onChange={(value) => update({ theirs: value })}
            options={[
              { value: "", label: t`The same language` },
              ...options.slice(1),
            ]}
            aria-labelledby="live-language-theirs"
          />
          <p className="text-muted-foreground text-xs">
            {t`Applies to your microphone and the call audio separately when the transcription service listens to them apart.`}
          </p>
        </div>
      </PopoverContent>
    </Popover>
  );
}
