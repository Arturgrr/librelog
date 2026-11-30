import { addDays, format, startOfWeek, subDays } from "date-fns";

import { TZDate } from "@anlg/utils";

import type { DictationStatsRow } from "./dictation-queries";

const TOP_APPS = 5;

/** The typing speeds time saved can assume, in words a minute. */
export const TYPING_SPEEDS = [20, 30, 40, 50, 60, 70, 80, 100, 120] as const;
export const DEFAULT_TYPING_SPEED = 40;

/** One of {@link TYPING_SPEEDS}: anything else stored reads as the default. */
export function typingSpeed(stored: unknown): number {
  return (
    TYPING_SPEEDS.find((speed) => speed === stored) ?? DEFAULT_TYPING_SPEED
  );
}

/**
 * How full a day's cell is drawn against the busiest day, from 0 (none) to 4
 * (more than three quarters of the busiest).
 */
export function calendarLevel(count: number, peak: number) {
  if (count <= 0 || peak <= 0) return 0;
  return Math.min(4, Math.ceil((count / peak) * 4));
}

export function summarizeDictations(
  rows: DictationStatsRow[],
  now: Date,
  timezone?: string,
  {
    weekStartsOn = 0,
    typingWpm = DEFAULT_TYPING_SPEED,
  }: { weekStartsOn?: 0 | 1; typingWpm?: number } = {},
) {
  const segmenters = new Map<string, Intl.Segmenter>();
  const countWords = (text: string, language: string | null) => {
    if (typeof Intl.Segmenter !== "function") {
      return text.split(/\s+/u).filter(Boolean).length;
    }
    const key = language?.trim() ?? "";
    let segmenter = segmenters.get(key);
    if (!segmenter) {
      try {
        segmenter = new Intl.Segmenter(key || undefined, {
          granularity: "word",
        });
      } catch {
        segmenter = new Intl.Segmenter(undefined, { granularity: "word" });
      }
      segmenters.set(key, segmenter);
    }
    let count = 0;
    for (const segment of segmenter.segment(text)) {
      if (segment.isWordLike) count += 1;
    }
    return count;
  };

  let words = 0;
  let timedWords = 0;
  let timedMs = 0;
  const days = new Map<string, number>();
  const hours = Array.from({ length: 24 }, () => 0);
  const apps = new Map<
    string,
    { name: string; count: number; latest: string; id: string }
  >();

  for (const row of rows) {
    const text = row.final_text.trim() ? row.final_text : row.raw_text;
    const count = countWords(text, row.language);
    words += count;
    const duration = Number(row.duration_ms);
    if (Number.isFinite(duration) && duration > 0) {
      timedWords += count;
      timedMs += duration;
    }

    const createdAt = Date.parse(row.created_at);
    if (Number.isFinite(createdAt)) {
      const local = timezone
        ? new TZDate(createdAt, timezone)
        : new Date(createdAt);
      const key = format(local, "yyyy-MM-dd");
      days.set(key, (days.get(key) ?? 0) + 1);
      hours[local.getHours()] += 1;
    }

    const id = row.target_app_id?.trim();
    const name = row.target_app_name?.trim();
    const key = id ? `id:${id}` : name ? `name:${name}` : null;
    if (!key) continue;
    const app = apps.get(key) ?? {
      name: "",
      count: 0,
      latest: "",
      id: id ?? "",
    };
    app.count += 1;
    if (name && row.created_at >= app.latest) {
      app.name = name;
      app.latest = row.created_at;
    }
    apps.set(key, app);
  }

  const localNow = timezone ? new TZDate(now, timezone) : now;
  let day = days.has(format(localNow, "yyyy-MM-dd"))
    ? localNow
    : subDays(localNow, 1);
  let streakDays = 0;
  while (days.has(format(day, "yyyy-MM-dd"))) {
    streakDays += 1;
    day = subDays(day, 1);
  }

  const today = format(localNow, "yyyy-MM-dd");
  const calendar = [];
  for (
    let date = startOfWeek(subDays(localNow, 364), { weekStartsOn });
    format(date, "yyyy-MM-dd") <= today;
    date = addDays(date, 1)
  ) {
    const key = format(date, "yyyy-MM-dd");
    calendar.push({ date, key, count: days.get(key) ?? 0 });
  }
  const busiest = Math.max(...hours);

  return {
    dictations: rows.length,
    words,
    wordsPerMinute:
      timedMs > 0 ? Math.round(timedWords / (timedMs / 60_000)) : null,
    streakDays,
    activeDays: days.size,
    // What typing the words would have taken, less the time spent speaking
    // them; only dictations whose duration is known count.
    timeSavedMs: Math.max(0, (timedWords / typingWpm) * 60_000 - timedMs),
    hours,
    // The earliest hour on a tie.
    busiestHour: busiest > 0 ? hours.indexOf(busiest) : null,
    calendar,
    topApps: [...apps.values()]
      .map(({ name, id, count }) => ({ name: name || id, count }))
      .sort((a, b) => b.count - a.count || a.name.localeCompare(b.name))
      .slice(0, TOP_APPS),
  };
}
