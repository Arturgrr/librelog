import { useLingui } from "@lingui/react/macro";
import type { ReactNode } from "react";

import { Check, Copy } from "@anlg/ui/components/icons";
import { Badge } from "@anlg/ui/components/ui/badge";
import { Button } from "@anlg/ui/components/ui/button";
import { cn } from "@anlg/utils";

import { copyText } from "~/settings/developers/clipboard";

export function ServerSection({
  title,
  description,
  action,
  children,
}: {
  title?: ReactNode;
  description?: ReactNode;
  action?: ReactNode;
  children: ReactNode;
}) {
  return (
    <section className="flex flex-col gap-4">
      {(title || action) && (
        <div className="flex items-center justify-between gap-3">
          <div className="flex min-w-0 flex-col gap-1">
            {title && (
              <h2 className="font-sans text-lg font-semibold">{title}</h2>
            )}
            {description && (
              <p className="text-muted-foreground text-xs">{description}</p>
            )}
          </div>
          {action}
        </div>
      )}
      {children}
    </section>
  );
}

export function StatusBadge({
  tone,
  children,
}: {
  tone: "ok" | "warn" | "danger" | "neutral";
  children: ReactNode;
}) {
  return (
    <Badge
      variant={tone === "danger" ? "destructive" : "secondary"}
      className={cn([
        tone === "ok" && "text-emerald-700 dark:text-emerald-400",
        tone === "warn" && "text-amber-700 dark:text-amber-400",
      ])}
    >
      {children}
    </Badge>
  );
}

export function Meter({
  value,
  max,
  className,
}: {
  value: number;
  max: number | null | undefined;
  className?: string;
}) {
  const pct = max ? Math.min(100, Math.round((value / max) * 100)) : 0;
  return (
    <div
      role="meter"
      aria-valuenow={pct}
      aria-valuemin={0}
      aria-valuemax={100}
      className={cn(["bg-layer-2 h-1.5 w-full rounded-full", className])}
    >
      <div
        className={cn([
          "h-full rounded-full",
          pct >= 85 ? "bg-amber-500" : "bg-contrast",
        ])}
        style={{ width: `${pct}%` }}
      />
    </div>
  );
}

export function CopyField({
  value,
  icon,
  message,
}: {
  value: string;
  icon?: ReactNode;
  message?: string;
}) {
  const { t } = useLingui();
  return (
    <div className="border-border bg-muted/30 flex min-w-0 items-center gap-2 rounded-md border px-2 py-1">
      {icon}
      <code className="scrollbar-hide min-w-0 flex-1 overflow-x-auto text-xs whitespace-nowrap">
        {value}
      </code>
      <Button
        type="button"
        variant="ghost"
        size="icon"
        className="size-6 shrink-0"
        aria-label={t`Copy`}
        onClick={() => void copyText(value, message ?? t`Copied`)}
      >
        <Copy className="size-3.5" />
      </Button>
    </div>
  );
}

export function DataTable({
  head,
  rows,
  empty,
}: {
  head: ReactNode[];
  rows: { key: string; cells: ReactNode[] }[];
  empty?: ReactNode;
}) {
  if (rows.length === 0 && empty) {
    return <p className="text-muted-foreground text-sm">{empty}</p>;
  }
  return (
    <div className="border-border overflow-x-auto rounded-md border">
      <table className="w-full text-sm">
        <thead>
          <tr className="text-muted-foreground border-border border-b text-left text-xs">
            {head.map((cell, index) => (
              <th key={index} className="px-3 py-2 font-medium">
                {cell}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {rows.map((row) => (
            <tr key={row.key} className="border-border border-b last:border-0">
              {row.cells.map((cell, index) => (
                <td key={index} className="px-3 py-2 align-middle">
                  {cell}
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

export function Ticks({ items }: { items: ReactNode[] }) {
  return (
    <ul className="flex flex-col gap-2 text-sm">
      {items.map((item, index) => (
        <li key={index} className="flex items-start gap-2">
          <Check className="mt-0.5 size-3.5 shrink-0 text-emerald-600" />
          <span>{item}</span>
        </li>
      ))}
    </ul>
  );
}

export function Segmented<T extends string>({
  value,
  options,
  onChange,
}: {
  value: T;
  options: { value: T; label: ReactNode }[];
  onChange: (value: T) => void;
}) {
  return (
    <div
      className="bg-layer-2 inline-flex self-start rounded-md p-0.5"
      role="radiogroup"
    >
      {options.map((option) => (
        <button
          key={option.value}
          type="button"
          role="radio"
          aria-checked={value === option.value}
          onClick={() => onChange(option.value)}
          className={cn([
            "rounded-sm px-3 py-1 text-xs",
            value === option.value
              ? "bg-layer-1 text-foreground shadow-sm"
              : "text-muted-foreground",
          ])}
        >
          {option.label}
        </button>
      ))}
    </div>
  );
}
