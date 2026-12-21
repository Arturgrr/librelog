/**
 * The date rail beside a long note list: notes grouped by day and month in
 * the order the list shows them, so a spot on the rail maps to a day.
 */

export type DateRailEntry = { id: string; title: string; time: Date };

export type DateRailDay = {
  key: string;
  date: Date;
  /** Index of the day's first note in the list. */
  start: number;
  ids: string[];
  titles: string[];
};

export type DateRailMonth = {
  key: string;
  date: Date;
  start: number;
  count: number;
};

export type DateRail = {
  total: number;
  days: DateRailDay[];
  months: DateRailMonth[];
};

function dateParts(date: Date, timeZone: string | undefined) {
  const parts = new Intl.DateTimeFormat("en-CA", {
    timeZone,
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
  }).formatToParts(date);
  const get = (type: string) =>
    parts.find((part) => part.type === type)?.value ?? "";
  return { year: get("year"), month: get("month"), day: get("day") };
}

export function buildDateRail(
  entries: DateRailEntry[],
  timeZone?: string,
): DateRail {
  const days: DateRailDay[] = [];
  const months: DateRailMonth[] = [];
  entries.forEach((entry, index) => {
    const { year, month, day } = dateParts(entry.time, timeZone);
    const dayKey = `${year}-${month}-${day}`;
    const monthKey = `${year}-${month}`;
    const lastDay = days[days.length - 1];
    if (lastDay?.key === dayKey) {
      lastDay.ids.push(entry.id);
      lastDay.titles.push(entry.title);
    } else {
      days.push({
        key: dayKey,
        date: entry.time,
        start: index,
        ids: [entry.id],
        titles: [entry.title],
      });
    }
    const lastMonth = months[months.length - 1];
    if (lastMonth?.key === monthKey) {
      lastMonth.count += 1;
    } else {
      months.push({ key: monthKey, date: entry.time, start: index, count: 1 });
    }
  });
  return { total: entries.length, days, months };
}

/** The day at a spot on the rail, from 0 (top) to 1 (bottom). */
export function dayAtFraction(rail: DateRail, fraction: number): number {
  if (rail.days.length === 0) return -1;
  const position = Math.min(
    rail.total - 1,
    Math.max(0, Math.floor(fraction * rail.total)),
  );
  let low = 0;
  let high = rail.days.length - 1;
  while (low < high) {
    const middle = Math.ceil((low + high) / 2);
    if (rail.days[middle].start <= position) low = middle;
    else high = middle - 1;
  }
  return low;
}

const DAY_MS = 86_400_000;

/**
 * The day a week or a month away from `from`, in list order: the first day
 * at least that far in time, or the list's end. `steps` is positive toward
 * the bottom of the list.
 */
export function dayAfterSpan(
  rail: DateRail,
  from: number,
  steps: number,
  span: "day" | "week" | "month",
): number {
  const last = rail.days.length - 1;
  if (span === "day") return Math.min(last, Math.max(0, from + steps));
  const origin = rail.days[from]?.date.getTime();
  if (origin === undefined) return from;
  const distance =
    span === "week"
      ? 7 * DAY_MS * Math.abs(steps)
      : 28 * DAY_MS * Math.abs(steps);
  const direction = Math.sign(steps);
  for (
    let index = from + direction;
    index >= 0 && index <= last;
    index += direction
  ) {
    if (Math.abs(rail.days[index].date.getTime() - origin) >= distance) {
      return index;
    }
  }
  return direction > 0 ? last : 0;
}
