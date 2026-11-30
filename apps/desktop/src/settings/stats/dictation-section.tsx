import { Plural, Trans, useLingui } from "@lingui/react/macro";

import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";
import { cn } from "@anlg/utils";

import {
  calendarLevel,
  summarizeDictations,
  TYPING_SPEEDS,
  typingSpeed,
} from "./dictation";
import { useDictationStats } from "./dictation-queries";
import { StatCard } from "./stat-card";
import { YearCalendar } from "./year-calendar";

import { useSetSettingValue } from "~/settings/queries";
import { useConfigValue } from "~/shared/config";
import { useNow, useTimezone, useWeekStartsOn } from "~/shared/hooks/useNow";

/** Dictation figures from the saved history, with what each dictation saved. */
export function useDictationSummary() {
  const query = useDictationStats();
  const now = useNow();
  const timezone = useTimezone();
  const weekStartsOn = useWeekStartsOn();
  const typingWpm = typingSpeed(useConfigValue("dictation_typing_wpm"));
  const stats = summarizeDictations(query.data ?? [], now, timezone, {
    weekStartsOn,
    typingWpm,
  });
  return { query, stats, typingWpm };
}

/** "2 h 5 min", "45 min" or "30 s", in the person's language. */
export function useDurationFormat() {
  const { i18n } = useLingui();
  return (ms: number) => {
    const minutes = Math.round(ms / 60_000);
    const unit = (value: number, unit: "hour" | "minute" | "second") =>
      new Intl.NumberFormat(i18n.locale, {
        style: "unit",
        unit,
        unitDisplay: "narrow",
      }).format(value);
    if (minutes >= 60) {
      const hours = Math.floor(minutes / 60);
      const rest = minutes % 60;
      return rest
        ? `${unit(hours, "hour")} ${unit(rest, "minute")}`
        : unit(hours, "hour");
    }
    if (minutes >= 1) return unit(minutes, "minute");
    return unit(Math.round(ms / 1_000), "second");
  };
}

/** "9 AM" or "09:00", in the person's language. */
export function useHourFormat() {
  const { i18n } = useLingui();
  const format = new Intl.DateTimeFormat(i18n.locale, {
    hour: "numeric",
    timeZone: "UTC",
  });
  return (hour: number) => format.format(new Date(Date.UTC(2026, 0, 1, hour)));
}

export function DictationSection() {
  const { t, i18n } = useLingui();
  const { query, stats, typingWpm } = useDictationSummary();
  const setTypingWpm = useSetSettingValue("dictation_typing_wpm");
  const duration = useDurationFormat();
  const hour = useHourFormat();
  const rows = query.data ?? [];
  const number = new Intl.NumberFormat(i18n.locale);
  const busiestHour =
    stats.busiestHour === null ? null : hour(stats.busiestHour);
  const peakDay = Math.max(...stats.calendar.map((day) => day.count));
  const peakHour = Math.max(...stats.hours);
  const metrics = [
    {
      label: t`Dictations`,
      value: number.format(stats.dictations),
      span: "min-[480px]:col-span-2",
    },
    {
      label: t`Words`,
      value: number.format(stats.words),
      span: "min-[480px]:col-span-2",
    },
    {
      label: t`Time saved`,
      value: duration(stats.timeSavedMs),
      span: "min-[480px]:col-span-2",
    },
    {
      label: t`Words per minute`,
      value:
        stats.wordsPerMinute === null
          ? "—"
          : number.format(stats.wordsPerMinute),
      span: "min-[480px]:col-span-2",
    },
    {
      label: t`Day streak`,
      value: number.format(stats.streakDays),
      span: "min-[480px]:col-span-2",
    },
    {
      label: t`Busiest hour`,
      value: busiestHour ?? "—",
      span: "min-[480px]:col-span-2",
    },
  ];
  const activeDays = number.format(stats.activeDays);

  return (
    <section className="flex flex-col gap-5" aria-label={t`Dictation`}>
      <h3 className="text-sm font-medium">
        <Trans>Dictation</Trans>
      </h3>
      {query.error ? (
        <p role="alert" className="text-muted-foreground text-sm">
          <Trans>
            Couldn't load your dictation statistics. Reopen this page to try
            again.
          </Trans>
        </p>
      ) : query.isLoading || !query.data ? (
        <p role="status" className="text-muted-foreground text-sm">
          <Trans>Loading your dictation statistics…</Trans>
        </p>
      ) : rows.length === 0 ? (
        <p className="text-muted-foreground text-sm">
          {query.retention === "off" ? (
            <Trans>
              Dictation history is off. Turn it on in Settings &gt; Dictation
              history to see statistics here.
            </Trans>
          ) : (
            <Trans>
              No saved dictations yet. Statistics appear here once you dictate.
            </Trans>
          )}
        </p>
      ) : (
        <>
          <dl className="grid grid-cols-1 gap-3 min-[480px]:grid-cols-6">
            {metrics.map((metric) => (
              <StatCard
                key={metric.label}
                label={metric.label}
                value={metric.value}
                className={metric.span}
              />
            ))}
          </dl>
          <div className="flex flex-wrap items-center justify-between gap-3">
            <p className="text-muted-foreground text-xs" id="typing-speed">
              <Trans>
                Time saved compares typing your words at this speed with the
                time you spent speaking them.
              </Trans>
            </p>
            <Select
              value={String(typingWpm)}
              onValueChange={(value) => setTypingWpm(Number(value))}
            >
              <SelectTrigger
                className="w-auto min-w-44"
                aria-label={t`Typing speed`}
                aria-describedby="typing-speed"
              >
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {TYPING_SPEEDS.map((speed) => {
                  const words = number.format(speed);
                  return (
                    <SelectItem key={speed} value={String(speed)}>
                      {t`Typing ${words} words per minute`}
                    </SelectItem>
                  );
                })}
              </SelectContent>
            </Select>
          </div>
          {busiestHour && (
            <section
              className="flex flex-col gap-3"
              aria-label={t`Dictations by hour`}
            >
              <h4 className="text-muted-foreground text-xs">
                <Trans>When you dictate</Trans>
              </h4>
              <div
                className="flex h-16 items-end gap-[3px]"
                role="img"
                aria-label={t`Dictations by hour: busiest at ${busiestHour}`}
              >
                {stats.hours.map((count, index) => (
                  <div
                    key={index}
                    className={cn([
                      "min-h-px flex-1 rounded-xs",
                      index === stats.busiestHour
                        ? "bg-foreground/70"
                        : "bg-foreground/20",
                    ])}
                    style={{ height: `${(count / peakHour) * 100}%` }}
                  />
                ))}
              </div>
              <div
                className="text-muted-foreground grid grid-cols-4 text-[10px]"
                aria-hidden="true"
              >
                {[0, 6, 12, 18].map((at) => (
                  <span key={at}>{hour(at)}</span>
                ))}
              </div>
            </section>
          )}
          <section
            className="flex flex-col gap-4"
            aria-label={t`Dictations over the past year`}
          >
            <div className="flex flex-wrap items-baseline justify-between gap-2">
              <h4 className="text-muted-foreground text-xs">
                <Trans>Dictations over the past year</Trans>
              </h4>
              <span className="text-muted-foreground text-xs">
                <Trans>Days with dictations: {activeDays}</Trans>
              </span>
            </div>
            <YearCalendar
              days={stats.calendar}
              label={t`Daily dictations`}
              level={(count) => calendarLevel(count, peakDay)}
              tooltip={(date, count) => t`${date}. Dictations: ${count}`}
              caption={<Trans>Darker days are your busiest.</Trans>}
            />
          </section>
          {stats.topApps.length > 0 && (
            <section
              className="flex flex-col gap-3"
              aria-label={t`Most-used apps`}
            >
              <h4 className="text-muted-foreground text-xs">
                <Trans>Most-used apps</Trans>
              </h4>
              <ol className="bg-card shadow-raised flex flex-col rounded-lg">
                {stats.topApps.map((app, index) => (
                  <li
                    key={`${index}:${app.name}`}
                    className="border-border flex items-center gap-3 border-b px-4 py-2.5 text-sm last:border-b-0"
                  >
                    <span className="text-muted-foreground w-4 tabular-nums">
                      {number.format(index + 1)}
                    </span>
                    <span className="min-w-0 flex-1 truncate">{app.name}</span>
                    <span className="text-muted-foreground tabular-nums">
                      <Plural
                        value={app.count}
                        one="# dictation"
                        other="# dictations"
                      />
                    </span>
                  </li>
                ))}
              </ol>
            </section>
          )}
          <p className="text-muted-foreground text-xs">
            {query.retention === "off" ? (
              <Trans>
                These figures cover only the dictations still saved. Dictation
                history is off, so new dictations are not counted.
              </Trans>
            ) : query.retention === "day" ? (
              <Trans>
                These figures cover only the dictations Librelog keeps: those
                from the last day.
              </Trans>
            ) : query.retention === "week" ? (
              <Trans>
                These figures cover only the dictations Librelog keeps: those
                from the last 7 days.
              </Trans>
            ) : query.retention === "month" ? (
              <Trans>
                These figures cover only the dictations Librelog keeps: those
                from the last 30 days.
              </Trans>
            ) : (
              <Trans>
                These figures cover every dictation Librelog keeps, until you
                delete it.
              </Trans>
            )}
          </p>
        </>
      )}
    </section>
  );
}

/** The headline dictation figures as one compact strip, for History. */
export function DictationStatsStrip() {
  const { t, i18n } = useLingui();
  const { query, stats } = useDictationSummary();
  const duration = useDurationFormat();
  const hour = useHourFormat();
  if (!query.data?.length) return null;
  const number = new Intl.NumberFormat(i18n.locale);
  const figures = [
    { label: t`Dictations`, value: number.format(stats.dictations) },
    { label: t`Words`, value: number.format(stats.words) },
    { label: t`Time saved`, value: duration(stats.timeSavedMs) },
    {
      label: t`Words per minute`,
      value:
        stats.wordsPerMinute === null
          ? "—"
          : number.format(stats.wordsPerMinute),
    },
    { label: t`Day streak`, value: number.format(stats.streakDays) },
    {
      label: t`Busiest hour`,
      value: stats.busiestHour === null ? "—" : hour(stats.busiestHour),
    },
  ];

  return (
    <dl
      className="bg-card shadow-raised grid grid-cols-3 gap-x-4 gap-y-3 rounded-lg px-4 py-3 min-[560px]:grid-cols-6"
      aria-label={t`Dictation statistics`}
    >
      {figures.map((figure) => (
        <div
          key={figure.label}
          className="flex min-w-0 flex-col-reverse gap-0.5"
        >
          <dt className="text-muted-foreground truncate text-[11px]">
            {figure.label}
          </dt>
          <dd className="text-sm font-medium tabular-nums">{figure.value}</dd>
        </div>
      ))}
    </dl>
  );
}
