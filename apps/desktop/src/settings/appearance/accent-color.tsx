import { Trans, useLingui } from "@lingui/react/macro";

import { Check } from "@anlg/ui/components/icons";
import { cn } from "@anlg/utils";

import { useSetSettingValue } from "~/settings/queries";
import { useConfigValue } from "~/shared/config";
import {
  ACCENT_COLORS,
  type AccentColor,
  normalizeAccentColor,
  setDocumentAccent,
} from "~/shared/theme/accent";

export function AccentColorSelector() {
  const { t } = useLingui();
  const value = normalizeAccentColor(useConfigValue("accent_color"));
  const setAccent = useSetSettingValue("accent_color");
  const labels: Record<AccentColor, string> = {
    default: t`Neutral`,
    blue: t`Blue`,
    violet: t`Violet`,
    pink: t`Pink`,
    red: t`Red`,
    orange: t`Orange`,
    green: t`Green`,
    teal: t`Teal`,
  };

  return (
    <section id="accent-color" className="flex flex-col gap-4">
      <div>
        <h3 className="text-lg font-semibold">
          <Trans>Accent color</Trans>
        </h3>
        <p className="text-muted-foreground mt-1 text-sm">
          <Trans>
            Colors buttons, switches, and focus outlines across Librelog.
          </Trans>
        </p>
      </div>
      <div
        role="radiogroup"
        aria-label={t`Accent color`}
        className="flex flex-wrap gap-3"
      >
        {(Object.keys(ACCENT_COLORS) as AccentColor[]).map((accent) => {
          const colors = ACCENT_COLORS[accent];
          const selected = value === accent;
          return (
            <button
              key={accent}
              type="button"
              role="radio"
              aria-checked={selected}
              aria-label={labels[accent]}
              title={labels[accent]}
              className={cn([
                "focus-visible:outline-ring flex size-8 cursor-pointer items-center justify-center rounded-full transition-[scale] focus-visible:outline-2 focus-visible:outline-offset-2 active:scale-95",
                selected &&
                  "ring-foreground ring-offset-background ring-2 ring-offset-2",
                !colors && "bg-foreground",
              ])}
              style={colors ? { backgroundColor: colors.light } : undefined}
              onClick={() => {
                setDocumentAccent(accent);
                setAccent(accent);
              }}
            >
              {selected && (
                <Check
                  aria-hidden="true"
                  className={cn([
                    "size-4",
                    colors ? "text-white" : "text-background",
                  ])}
                />
              )}
            </button>
          );
        })}
      </div>
    </section>
  );
}
