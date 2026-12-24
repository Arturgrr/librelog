import { useLingui } from "@lingui/react/macro";

import { useCurrentDay } from "./useCurrentDay";

function startOfDay(time: number) {
  return new Date(time).setHours(0, 0, 0, 0);
}

/** Items already in order of time, under the day each belongs to. */
export function useDayGroups<T>(
  items: readonly T[],
  timeOf: (item: T) => number,
): { label: string; items: T[] }[] {
  const { t, i18n } = useLingui();
  useCurrentDay();
  const today = startOfDay(Date.now());
  const yesterday = startOfDay(today - 1);
  const groups: { day: number; label: string; items: T[] }[] = [];
  for (const item of items) {
    const day = startOfDay(timeOf(item));
    const last = groups[groups.length - 1];
    if (last?.day === day) {
      last.items.push(item);
      continue;
    }
    groups.push({
      day,
      label:
        day === today
          ? t`Today`
          : day === yesterday
            ? t`Yesterday`
            : i18n.date(new Date(day), { dateStyle: "medium" }),
      items: [item],
    });
  }
  return groups;
}
