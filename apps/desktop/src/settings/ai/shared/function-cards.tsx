import { Trans, useLingui } from "@lingui/react/macro";
import type { ReactNode } from "react";

import { Check, Plus } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { focusRingClassName } from "@anlg/ui/lib/focus-ring";
import { cn } from "@anlg/utils";

import { ProviderTile } from "./provider-list";

export type ModelFunctionCard<Id extends string> = {
  id: Id;
  label: string;
  icon?: ReactNode;
  model?: string;
  provider?: string;
  /** It has no model of its own: whose it uses, such as "same as notes". */
  follows?: string;
};

/** The model each function uses; the list below changes the pressed one's. */
export function ModelFunctionCards<Id extends string>({
  functions,
  active,
  onChoose,
  onUseEverywhere,
}: {
  functions: ModelFunctionCard<Id>[];
  active: Id;
  onChoose: (id: Id) => void;
  onUseEverywhere?: () => void;
}) {
  const { t } = useLingui();
  const label = functions.find(({ id }) => id === active)?.label ?? "";
  return (
    <section aria-label={t`In use`} className="flex flex-col gap-2">
      <div className="flex min-h-7 flex-wrap items-center justify-between gap-x-2">
        <h3 className="text-small text-faint font-medium">
          <Trans>In use. Click a function and choose its model below.</Trans>
        </h3>
        {onUseEverywhere ? (
          <Button size="sm" variant="ghost" onClick={onUseEverywhere}>
            <Trans>Use the {label} model everywhere</Trans>
          </Button>
        ) : null}
      </div>
      <div
        role="group"
        aria-label={t`Function`}
        className="@container grid grid-cols-[repeat(auto-fit,minmax(12rem,1fr))] gap-2"
      >
        {functions.map((entry) => (
          <button
            key={entry.id}
            type="button"
            aria-pressed={entry.id === active}
            onClick={() => onChoose(entry.id)}
            className={cn([
              "flex min-w-0 items-center gap-2.5 rounded-lg border px-3 py-2.5 text-left",
              focusRingClassName,
              entry.id === active
                ? "border-border-strong bg-hover"
                : "border-border bg-layer-1 hover:bg-hover",
            ])}
          >
            <ProviderTile>
              {entry.icon ?? <Plus size={14} className="text-icon-muted" />}
            </ProviderTile>
            <span className="flex min-w-0 flex-1 flex-col">
              <span
                className={cn([
                  "text-small truncate",
                  entry.id === active
                    ? "text-foreground font-medium"
                    : "text-faint",
                ])}
              >
                {entry.label}
              </span>
              <span className="truncate font-medium">
                {entry.model ?? t`Choose`}
                {entry.provider ? (
                  <span className="text-faint font-normal">
                    {" · "}
                    {entry.follows ?? entry.provider}
                  </span>
                ) : null}
              </span>
            </span>
            {entry.id === active ? (
              <Check size={14} className="shrink-0" aria-hidden />
            ) : null}
          </button>
        ))}
      </div>
    </section>
  );
}
