import type { DigestPeriod, WorkflowSchedule } from "./workflows";

const DAY_MS = 24 * 60 * 60 * 1000;

/**
 * How late a run may still start: a computer that was asleep or off at the
 * scheduled time catches up when it wakes the same day, but a digest days
 * old would only be noise.
 */
export const SCHEDULE_CATCH_UP_MS = 12 * 60 * 60 * 1000;

/** The latest time `schedule` named at or before `now`, in local time. */
export function latestScheduledTime(
  schedule: WorkflowSchedule,
  now: Date,
): Date {
  const [hours, minutes] = schedule.time.split(":").map(Number);
  const candidate = new Date(now);
  candidate.setHours(hours ?? 0, minutes ?? 0, 0, 0);
  if (candidate > now) candidate.setDate(candidate.getDate() - 1);
  if (schedule.frequency === "weekly") {
    const back = (candidate.getDay() - schedule.weekday + 7) % 7;
    candidate.setDate(candidate.getDate() - back);
  }
  return candidate;
}

/**
 * Whether a scheduled workflow should run now: its latest scheduled time has
 * passed since it last ran, and not so long ago that it is stale.
 */
export function isScheduleDue(
  schedule: WorkflowSchedule,
  lastRunAt: string | null,
  now: Date,
): boolean {
  const due = latestScheduledTime(schedule, now);
  if (now.getTime() - due.getTime() > SCHEDULE_CATCH_UP_MS) return false;
  const last = lastRunAt ? new Date(lastRunAt) : null;
  return !last || Number.isNaN(last.getTime()) || last < due;
}

/** The start of the meetings a digest of `period` covers, ending `now`. */
export function digestStart(period: DigestPeriod, now: Date): Date {
  return new Date(now.getTime() - (period === "day" ? 1 : 7) * DAY_MS);
}
