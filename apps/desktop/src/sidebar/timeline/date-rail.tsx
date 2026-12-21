import { useLingui } from "@lingui/react/macro";
import { type RefObject, useMemo, useState } from "react";

import { cn } from "@anlg/utils";

import {
  buildDateRail,
  type DateRailEntry,
  dayAfterSpan,
  dayAtFraction,
} from "./utils/date-rail";

// Short lists fit on screen; the rail only helps once scrolling gets long.
export const DATE_RAIL_MIN_NOTES = 40;
const MAX_TITLES = 5;

/**
 * A thin bar beside a long note list. Pointing at it shows a day and its
 * notes; clicking jumps there. With the keyboard, arrows move a day, Page Up
 * and Page Down a week, and Shift with them a month.
 */
export function TimelineDateRail({
  entries,
  timezone,
  scrollContainerRef,
  topClassName,
}: {
  entries: DateRailEntry[];
  timezone?: string;
  scrollContainerRef: RefObject<HTMLDivElement | null>;
  topClassName: string;
}) {
  const { t, i18n } = useLingui();
  const rail = useMemo(
    () => buildDateRail(entries, timezone),
    [entries, timezone],
  );
  const [hovered, setHovered] = useState<{ day: number; y: number } | null>(
    null,
  );
  const [focusedDay, setFocusedDay] = useState(0);

  const formatDay = (date: Date) =>
    new Intl.DateTimeFormat(i18n.locale, {
      timeZone: timezone,
      weekday: "short",
      day: "numeric",
      month: "short",
      year: "numeric",
    }).format(date);
  const formatMonth = (date: Date) =>
    new Intl.DateTimeFormat(i18n.locale, {
      timeZone: timezone,
      month: "short",
    }).format(date);

  const jumpTo = (dayIndex: number) => {
    const day = rail.days[dayIndex];
    if (!day) return;
    setFocusedDay(dayIndex);
    const nodes = scrollContainerRef.current?.querySelectorAll<HTMLElement>(
      "[data-sidebar-timeline-session-id]",
    );
    Array.from(nodes ?? [])
      .find(
        (node) =>
          node.getAttribute("data-sidebar-timeline-session-id") === day.ids[0],
      )
      ?.scrollIntoView({ block: "center" });
  };

  const dayFromPointer = (event: React.MouseEvent<HTMLDivElement>) => {
    const box = event.currentTarget.getBoundingClientRect();
    const y = event.clientY - box.top;
    return { day: dayAtFraction(rail, y / box.height), y };
  };

  if (rail.days.length === 0) return null;
  const shown = hovered ? rail.days[hovered.day] : null;
  const current = rail.days[focusedDay] ?? rail.days[0];

  return (
    <div
      data-sidebar-timeline-date-rail
      role="slider"
      tabIndex={0}
      aria-label={t`Jump to a date`}
      aria-orientation="vertical"
      aria-valuemin={0}
      aria-valuemax={rail.days.length - 1}
      aria-valuenow={focusedDay}
      aria-valuetext={formatDay(current.date)}
      className={cn([
        "group/rail absolute right-0 bottom-0 z-30 w-2 cursor-pointer touch-none",
        "focus-visible:ring-ring/50 rounded-full outline-none focus-visible:w-12 focus-visible:ring-2",
        "hover:w-12",
        topClassName,
      ])}
      onPointerMove={(event) => setHovered(dayFromPointer(event))}
      onPointerLeave={() => setHovered(null)}
      onClick={(event) => jumpTo(dayFromPointer(event).day)}
      onKeyDown={(event) => {
        const steps =
          event.key === "ArrowDown" || event.key === "PageDown"
            ? 1
            : event.key === "ArrowUp" || event.key === "PageUp"
              ? -1
              : 0;
        if (steps === 0) return;
        event.preventDefault();
        const span = event.key.startsWith("Arrow")
          ? "day"
          : event.shiftKey
            ? "month"
            : "week";
        jumpTo(dayAfterSpan(rail, focusedDay, steps, span));
      }}
    >
      <div className="flex h-full flex-col py-1">
        {rail.months.map((month) => (
          <div
            key={month.key}
            style={{ flexGrow: month.count }}
            className="border-border/60 relative min-h-px border-t first:border-t-0"
          >
            <span className="text-muted-foreground pointer-events-none absolute top-0 right-3 hidden text-[10px] leading-none group-hover/rail:block group-focus-visible/rail:block">
              {formatMonth(month.date)}
            </span>
          </div>
        ))}
      </div>
      {shown && hovered ? (
        <div
          aria-hidden
          style={{ top: hovered.y }}
          className="bg-popover text-popover-foreground pointer-events-none absolute right-12 z-40 w-48 -translate-y-1/2 rounded-md border p-2 text-xs shadow-md"
        >
          <p className="font-medium">{formatDay(shown.date)}</p>
          <ul className="text-muted-foreground mt-1 flex flex-col gap-0.5">
            {shown.titles.slice(0, MAX_TITLES).map((title, index) => (
              <li key={`${shown.ids[index]}`} className="truncate">
                {title || t`Untitled`}
              </li>
            ))}
            {shown.titles.length > MAX_TITLES ? (
              <li>{t`and ${shown.titles.length - MAX_TITLES} more`}</li>
            ) : null}
          </ul>
        </div>
      ) : null}
    </div>
  );
}
