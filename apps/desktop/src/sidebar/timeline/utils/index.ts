import { t } from "@lingui/core/macro";

import {
  addDays,
  differenceInCalendarDays,
  differenceInCalendarMonths,
  safeParseDate,
  startOfDay,
  startOfMonth,
  TZDate,
} from "@anlg/utils";

import { inFolder } from "~/folders/names";
import { compareFolderPaths, folderPathMatchesFilter } from "~/session/folders";
import { sidebarItemFolders } from "~/sidebar/item-fields";

export type TimelineGroupBy = "date" | "folder";
export type TimelineSortOrder = "newest" | "oldest";

function toTZ(date: Date, timezone?: string): Date {
  return timezone ? new TZDate(date, timezone) : date;
}

export type TimelineSessionRow = {
  title?: string | null;
  created_at?: string | null;
  folder_id?: string | null;
  /** Folders the note is also filed in, besides its main `folder_id`. */
  extra_folder_ids?: string[];
  locked?: boolean | number | null;
};

export type TimelineSessionsTable =
  | Record<string, TimelineSessionRow>
  | null
  | undefined;

export type TimelineItem = {
  type: "session";
  id: string;
  data: TimelineSessionRow;
};

export type TimelinePrecision = "time" | "date";

export type TimelineBucket = {
  label: string;
  precision: TimelinePrecision;
  items: TimelineItem[];
};

export type TimelineIndicatorPlacement =
  | { type: "before"; index: number }
  | { type: "after" };

type BucketInfo = {
  label: string;
  sortKey: number;
  precision: TimelinePrecision;
};

export function getBucketInfo(
  date: Date,
  timezone?: string,
  now: Date = new Date(),
): BucketInfo {
  const tzDate = toTZ(date, timezone);
  const tzNow = toTZ(now, timezone);
  const daysDiff = differenceInCalendarDays(tzDate, tzNow);
  const sortKey = startOfDay(tzDate).getTime();
  const absDays = Math.abs(daysDiff);

  if (daysDiff === 0) {
    return { label: t`Today`, sortKey, precision: "time" };
  }

  if (daysDiff === -1) {
    return { label: t`Yesterday`, sortKey, precision: "time" };
  }

  if (daysDiff === 1) {
    return { label: t`Tomorrow`, sortKey, precision: "time" };
  }

  if (daysDiff < 0) {
    if (absDays <= 6) {
      return { label: t`${absDays} days ago`, sortKey, precision: "time" };
    }

    if (absDays <= 27) {
      const weeks = Math.max(1, Math.round(absDays / 7));
      const weekRangeEndDay = Math.max(7, weeks * 7 - 3);
      const weekRangeEnd = new Date(
        now.getTime() - weekRangeEndDay * 24 * 60 * 60 * 1000,
      );
      const weekSortKey = startOfDay(toTZ(weekRangeEnd, timezone)).getTime();

      return {
        label: weeks === 1 ? t`a week ago` : t`${weeks} weeks ago`,
        sortKey: weekSortKey,
        precision: "date",
      };
    }

    let months = Math.abs(differenceInCalendarMonths(tzDate, tzNow));
    if (months === 0) {
      months = 1;
    }
    const monthStartKey = startOfMonth(tzDate).getTime();
    const lastDayInMonthBucket = new Date(
      now.getTime() - 28 * 24 * 60 * 60 * 1000,
    );
    const lastDayKey = startOfDay(
      toTZ(lastDayInMonthBucket, timezone),
    ).getTime();
    const monthSortKey = Math.min(monthStartKey, lastDayKey);
    return {
      label: months === 1 ? t`a month ago` : t`${months} months ago`,
      sortKey: monthSortKey,
      precision: "date",
    };
  }

  if (absDays <= 6) {
    return { label: t`in ${absDays} days`, sortKey, precision: "time" };
  }

  if (absDays <= 27) {
    const weeks = Math.max(1, Math.round(absDays / 7));
    const weekRangeStartDay = Math.max(7, weeks * 7 - 3);
    const weekRangeStart = new Date(
      now.getTime() + weekRangeStartDay * 24 * 60 * 60 * 1000,
    );
    const weekSortKey = startOfDay(toTZ(weekRangeStart, timezone)).getTime();

    return {
      label: weeks === 1 ? t`next week` : t`in ${weeks} weeks`,
      sortKey: weekSortKey,
      precision: "date",
    };
  }

  let months = differenceInCalendarMonths(tzDate, tzNow);
  if (months === 0) {
    months = 1;
  }
  const monthStartKey = startOfMonth(tzDate).getTime();
  const firstDayInMonthBucket = new Date(
    now.getTime() + 28 * 24 * 60 * 60 * 1000,
  );
  const firstDayKey = startOfDay(
    toTZ(firstDayInMonthBucket, timezone),
  ).getTime();
  const monthSortKey = Math.max(monthStartKey, firstDayKey);
  return {
    label: months === 1 ? t`next month` : t`in ${months} months`,
    sortKey: monthSortKey,
    precision: "date",
  };
}

function calculateIndicatorIndex(
  entries: Array<{ timestamp: Date | null }>,
  current: Date,
  sortOrder: TimelineSortOrder = "newest",
): number {
  const index = entries.findIndex(({ timestamp }) => {
    if (!timestamp) {
      return true;
    }

    return sortOrder === "oldest"
      ? timestamp.getTime() >= current.getTime()
      : timestamp.getTime() < current.getTime();
  });

  if (index === -1) {
    return entries.length;
  }

  return index;
}

export function getItemTimestamp(item: TimelineItem): Date | null {
  return safeParseDate(item.data.created_at);
}

export function calculateTodayIndicatorPlacement(
  entries: Array<{ item: TimelineItem; timestamp: Date | null }>,
  current: Date,
  sortOrder: TimelineSortOrder = "newest",
): TimelineIndicatorPlacement {
  const indicatorIndex = calculateIndicatorIndex(entries, current, sortOrder);
  if (indicatorIndex === entries.length) {
    return { type: "after" };
  }

  return { type: "before", index: indicatorIndex };
}

export function filterTimelineSessionsByFolder(
  timelineSessionsTable: TimelineSessionsTable,
  folderFilter: string | null,
): TimelineSessionsTable {
  if (folderFilter === null || !timelineSessionsTable) {
    return timelineSessionsTable;
  }

  return Object.fromEntries(
    Object.entries(timelineSessionsTable).filter(
      ([, row]) =>
        folderPathMatchesFilter(row.folder_id, folderFilter) ||
        // A note with extra folders but no main one still counts as unfiled.
        (folderFilter !== "" &&
          (row.extra_folder_ids ?? []).some((path) =>
            folderPathMatchesFilter(path, folderFilter),
          )),
    ),
  );
}

/**
 * `query` finds words of the title and folders, only folders when it starts
 * with `#`. `folders` keeps the notes in any of them or their subfolders.
 */
export function filterTimelineSessionsBySearch(
  timelineSessionsTable: TimelineSessionsTable,
  { folders, query }: { folders: readonly string[]; query: string },
): TimelineSessionsTable {
  const onlyFolders = query.trim().startsWith("#");
  const wanted = query.trim().replace(/^#/, "").toLocaleLowerCase();
  if ((!folders.length && !wanted) || !timelineSessionsTable) {
    return timelineSessionsTable;
  }

  return Object.fromEntries(
    Object.entries(timelineSessionsTable).filter(([, row]) => {
      const own = sidebarItemFolders(row);
      if (folders.length && !folders.some((folder) => inFolder(own, folder))) {
        return false;
      }
      const text = onlyFolders ? own : [row.title ?? "", ...own];
      return text.some((part) => part.toLocaleLowerCase().includes(wanted));
    }),
  );
}

type DatedTimelineItem = { item: TimelineItem; time: number };

// Each date is parsed once here rather than in every comparison and bucket
// lookup, which with thousands of notes is most of the cost.
function collectTimelineItems(
  timelineSessionsTable: TimelineSessionsTable,
): DatedTimelineItem[] {
  if (!timelineSessionsTable) {
    return [];
  }

  return Object.entries(timelineSessionsTable).flatMap(([sessionId, row]) => {
    const date = safeParseDate(row.created_at);
    return date
      ? [
          {
            item: { type: "session" as const, id: sessionId, data: row },
            time: date.getTime(),
          },
        ]
      : [];
  });
}

function compareTimelineItems(
  left: DatedTimelineItem,
  right: DatedTimelineItem,
  sortOrder: TimelineSortOrder,
): number {
  if (left.time !== right.time) {
    return sortOrder === "newest"
      ? right.time - left.time
      : left.time - right.time;
  }

  return (left.item.data.title ?? "Untitled").localeCompare(
    right.item.data.title ?? "Untitled",
  );
}

/** A note in several folders is listed under each of them. */
function buildFolderBuckets(items: TimelineItem[]): TimelineBucket[] {
  const buckets = new Map<string, TimelineItem[]>();
  const unfiled: TimelineItem[] = [];
  for (const item of items) {
    const folders = sidebarItemFolders(item.data);
    if (folders.length === 0) unfiled.push(item);
    for (const path of folders) {
      buckets.set(path, [...(buckets.get(path) ?? []), item]);
    }
  }
  return [
    ...[...buckets]
      .sort(([left], [right]) => compareFolderPaths(left, right))
      .map(([label, items]) => ({ label, items, precision: "date" as const })),
    ...(unfiled.length
      ? [{ label: t`No folder`, items: unfiled, precision: "date" as const }]
      : []),
  ];
}

/**
 * The bucket of each time, worked out once per calendar day: a note's bucket
 * depends only on its day, and time zone math per note is slow enough to
 * stall a library of thousands. Items arrive sorted, so the last day found
 * nearly always holds the next item.
 */
function createDayBucketLookup(timezone: string | undefined, now: Date) {
  let day: { start: number; end: number; info: BucketInfo } | null = null;
  return (time: number): BucketInfo => {
    if (day && time >= day.start && time < day.end) {
      return day.info;
    }
    const date = toTZ(new Date(time), timezone);
    const start = startOfDay(date);
    day = {
      start: start.getTime(),
      end: startOfDay(addDays(start, 1)).getTime(),
      info: getBucketInfo(date, timezone, now),
    };
    return day.info;
  };
}

function buildDateBuckets({
  items,
  sortOrder,
  timezone,
}: {
  items: DatedTimelineItem[];
  sortOrder: TimelineSortOrder;
  timezone?: string;
}): TimelineBucket[] {
  const bucketMap = new Map<
    string,
    { sortKey: number; precision: TimelinePrecision; items: TimelineItem[] }
  >();
  const bucketOf = createDayBucketLookup(timezone, new Date());

  items.forEach(({ item, time }) => {
    const bucket = bucketOf(time);

    if (!bucketMap.has(bucket.label)) {
      bucketMap.set(bucket.label, {
        sortKey: bucket.sortKey,
        precision: bucket.precision,
        items: [],
      });
    }
    bucketMap.get(bucket.label)!.items.push(item);
  });

  return Array.from(bucketMap.entries())
    .sort((left, right) =>
      sortOrder === "newest"
        ? right[1].sortKey - left[1].sortKey
        : left[1].sortKey - right[1].sortKey,
    )
    .map(
      ([label, value]) =>
        ({
          label,
          items: value.items,
          precision: value.precision,
        }) satisfies TimelineBucket,
    );
}

export function buildTimelineBuckets({
  timelineSessionsTable,
  timezone,
  groupBy = "date",
  sortOrder = "newest",
}: {
  timelineSessionsTable: TimelineSessionsTable;
  timezone?: string;
  groupBy?: TimelineGroupBy;
  sortOrder?: TimelineSortOrder;
}): TimelineBucket[] {
  const items = collectTimelineItems(timelineSessionsTable);

  items.sort((left, right) => compareTimelineItems(left, right, sortOrder));

  if (groupBy === "folder") {
    return buildFolderBuckets(items.map(({ item }) => item));
  }

  return buildDateBuckets({ items, sortOrder, timezone });
}
