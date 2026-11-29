import { Trans, useLingui } from "@lingui/react/macro";
import type { ReactNode } from "react";

import { cn } from "@anlg/utils";

import type { SttModelEntry } from "./catalog";
import { compareModels } from "./model-benchmarks";
import { displayModelLabel, formatModelSize } from "./shared";

import { Chip } from "~/settings/ai/shared/chip";
import { DetailSection } from "~/settings/ai/shared/provider-detail";
import { getBaseLanguageDisplayName } from "~/settings/general/language";

/** Up to three on-device models side by side for the spoken language. */
export function SttModelCompare({
  models,
  languages,
  inUse,
}: {
  models: readonly SttModelEntry[];
  languages: readonly string[];
  inUse: string | undefined;
}) {
  const { t, i18n } = useLingui();
  const { columns, records, bestErrors } = compareModels(
    models,
    languages,
    inUse,
  );
  if (columns.length < 2) return null;
  const language = languages[0]
    ? getBaseLanguageDisplayName(languages[0], i18n.locale)
    : null;

  const rows: Array<{
    label: ReactNode;
    cell: (model: SttModelEntry, index: number) => ReactNode;
    best?: number;
  }> = [
    {
      label: language ? (
        <Trans>Errors in {language}</Trans>
      ) : (
        <Trans>Errors</Trans>
      ),
      best: bestErrors ?? undefined,
      cell: (_, index) => {
        const record = records[index];
        return record ? (
          <span title={record.source}>
            {record.value.toLocaleString(i18n.locale)}%{" "}
            {record.metric === "wer" ? t`of words` : t`of characters`}
            <span className="text-faint block text-[11px]">
              {record.dataset}
            </span>
          </span>
        ) : (
          <span className="text-faint">
            <Trans>Not measured</Trans>
          </span>
        );
      },
    },
    {
      label: <Trans>When it transcribes</Trans>,
      cell: (model) =>
        model.mode === "live" ? (
          <Trans>Live, no wait</Trans>
        ) : (
          <Trans>After you stop</Trans>
        ),
    },
    {
      label: <Trans>Languages</Trans>,
      cell: (model) => {
        const spoken = model.languages ?? [];
        if (spoken.includes("*")) return <Trans>About 100</Trans>;
        const [only] = spoken;
        if (only && spoken.length === 1)
          return getBaseLanguageDisplayName(only, i18n.locale);
        return spoken.length;
      },
    },
    {
      label: <Trans>Size</Trans>,
      cell: (model) => formatModelSize(model.sizeBytes) ?? "—",
    },
  ];

  return (
    <DetailSection title={<Trans>Compare</Trans>}>
      <div
        role="table"
        aria-label={t`Model comparison`}
        className={cn([
          "grid gap-x-3 text-xs",
          columns.length === 3
            ? "grid-cols-[minmax(6rem,1fr)_repeat(3,minmax(0,1fr))]"
            : "grid-cols-[minmax(6rem,1fr)_repeat(2,minmax(0,1fr))]",
        ])}
      >
        <div role="row" className="contents">
          <span role="columnheader" />
          {columns.map((model) => (
            <div
              key={model.id}
              role="columnheader"
              className={cn([
                "flex flex-col items-start gap-1 rounded-t-md px-2 pt-2 pb-1",
                model.recommended && "bg-layer-2",
              ])}
            >
              <span className="text-sm font-medium">
                {displayModelLabel(model.id, model.displayName)}
              </span>
              <span className="flex flex-wrap gap-1">
                {model.recommended ? (
                  <Chip emphasis>
                    <Trans>Recommended</Trans>
                  </Chip>
                ) : null}
                {model.id === inUse ? (
                  <Chip>
                    <Trans>In use</Trans>
                  </Chip>
                ) : null}
              </span>
            </div>
          ))}
        </div>
        {rows.map((row, rowIndex) => (
          <div key={rowIndex} role="row" className="contents">
            <span
              role="rowheader"
              className="text-muted-foreground border-border border-t py-1.5"
            >
              {row.label}
            </span>
            {columns.map((model, index) => (
              <span
                key={model.id}
                role="cell"
                className={cn([
                  "border-border border-t px-2 py-1.5",
                  model.recommended && "bg-layer-2",
                  rowIndex === rows.length - 1 && "rounded-b-md",
                  row.best === index && "font-semibold",
                ])}
              >
                {row.cell(model, index)}
              </span>
            ))}
          </div>
        ))}
      </div>
      <p className="text-faint text-xs">
        <Trans>
          Error rates are measured on public test recordings; lower is better.
          Only figures from the same test are compared, and the lowest is in
          bold.
        </Trans>
      </p>
    </DetailSection>
  );
}
