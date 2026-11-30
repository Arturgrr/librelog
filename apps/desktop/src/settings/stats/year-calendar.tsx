import { Trans, useLingui } from "@lingui/react/macro";
import type { ReactNode } from "react";

import { cn } from "@anlg/utils";

import { Tracker } from "./tremor/tracker";

import { useTimezone } from "~/shared/hooks/useNow";

const LEVEL_COLORS = [
  "bg-muted",
  "bg-foreground/20",
  "bg-foreground/40",
  "bg-foreground/60",
  "bg-foreground/80",
];

/**
 * A year of days as a week-by-week grid, each day drawn at `level` (0 to 4),
 * with month and weekday labels and a Less–More legend beside `caption`.
 */
export function YearCalendar({
  days,
  label,
  level,
  tooltip,
  caption,
}: {
  days: { date: Date; key: string; count: number }[];
  label: string;
  level: (count: number) => number;
  tooltip: (date: string, count: number) => string;
  caption: ReactNode;
}) {
  const { i18n } = useLingui();
  const timezone = useTimezone();
  const dateFormat = new Intl.DateTimeFormat(i18n.locale, {
    dateStyle: "long",
    timeZone: timezone,
  });
  const monthFormat = new Intl.DateTimeFormat(i18n.locale, {
    month: "short",
    timeZone: timezone,
  });
  const weekdayFormat = new Intl.DateTimeFormat(i18n.locale, {
    weekday: "short",
    timeZone: timezone,
  });
  const columns = days.filter((_, index) => index % 7 === 0);

  return (
    <>
      <div
        className="overflow-x-auto pb-1"
        tabIndex={0}
        role="region"
        aria-label={label}
      >
        <div className="min-w-[620px]">
          <div
            className="text-muted-foreground mb-2 ml-10 grid auto-cols-fr grid-flow-col gap-[3px] text-[10px]"
            aria-hidden="true"
          >
            {columns.map((day, index) => (
              <span
                key={day.key}
                className="overflow-visible whitespace-nowrap"
              >
                {index === 0 ||
                day.date.getMonth() !== columns[index - 1].date.getMonth()
                  ? monthFormat.format(day.date)
                  : ""}
              </span>
            ))}
          </div>
          <div className="flex gap-2">
            <div
              className="text-muted-foreground grid w-8 shrink-0 grid-rows-7 gap-[3px] text-[9px]"
              aria-hidden="true"
            >
              {days.slice(0, 7).map((day, index) => (
                <span key={day.key} className="flex items-center">
                  {index % 2 === 1 ? weekdayFormat.format(day.date) : ""}
                </span>
              ))}
            </div>
            <Tracker
              className="flex-1"
              aria-label={label}
              data={days.map((day) => ({
                key: day.key,
                color: LEVEL_COLORS[level(day.count)],
                tooltip: tooltip(dateFormat.format(day.date), day.count),
              }))}
            />
          </div>
        </div>
      </div>
      <div className="text-muted-foreground flex flex-wrap items-center justify-between gap-3 text-xs">
        <span>{caption}</span>
        <div className="flex items-center gap-1.5" aria-hidden="true">
          <span>
            <Trans>Less</Trans>
          </span>
          {LEVEL_COLORS.map((color) => (
            <span key={color} className={cn(["size-2.5 rounded-xs", color])} />
          ))}
          <span>
            <Trans>More</Trans>
          </span>
        </div>
      </div>
    </>
  );
}
