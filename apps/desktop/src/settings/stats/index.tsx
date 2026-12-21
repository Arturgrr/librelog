import { Trans, useLingui } from "@lingui/react/macro";
import { useState } from "react";

import { summarizeActivity } from "./activity";
import { DateRangeFilter } from "./date-range";
import { DictationSection } from "./dictation-section";
import { ConversationPatterns } from "./insights";
import { useActivity } from "./queries";
import { ShareInsightsButton } from "./share-card-dialog";
import { StatCard } from "./stat-card";
import { YearCalendar } from "./year-calendar";

import { SettingsPageTitle } from "~/settings/page-title";
import { useNow, useTimezone, useWeekStartsOn } from "~/shared/hooks/useNow";

export function SettingsInsights() {
  const { t, i18n } = useLingui();
  const activity = useActivity();
  const now = useNow();
  const timezone = useTimezone();
  const weekStartsOn = useWeekStartsOn();
  const [range, setRange] = useState<"all" | "30d" | "7d">("all");
  const stats = summarizeActivity(
    activity.data ?? [],
    now,
    timezone,
    weekStartsOn,
    range,
  );
  const number = new Intl.NumberFormat(i18n.locale);
  const metrics = [
    { label: t`Conversations`, value: number.format(stats.conversations) },
    {
      label: t`Hours transcribed`,
      value: number.format(Math.round(stats.hours * 10) / 10),
    },
    { label: t`Active days`, value: number.format(stats.activeDays) },
  ];

  return (
    <div className="flex w-full min-w-0 flex-col gap-8">
      <div className="flex items-center justify-between gap-3">
        <SettingsPageTitle title={<Trans>Your insights</Trans>} />
        {!activity.isLoading && !activity.error && <ShareInsightsButton />}
      </div>
      {activity.error ? (
        <p role="alert" className="text-muted-foreground text-sm">
          <Trans>
            Couldn't load your insights. Reopen this page to try again.
          </Trans>
        </p>
      ) : activity.isLoading ? (
        <p role="status" className="text-muted-foreground text-sm">
          <Trans>Loading your insights…</Trans>
        </p>
      ) : (
        <>
          <section className="flex flex-col gap-5" aria-label={t`Overview`}>
            <div className="flex items-center justify-between gap-3">
              <h3 className="text-sm font-medium">
                <Trans>Overview</Trans>
              </h3>
              <DateRangeFilter value={range} onChange={setRange} />
            </div>
            <dl className="grid grid-cols-1 gap-3 min-[480px]:grid-cols-3">
              {metrics.map((metric) => (
                <StatCard
                  key={metric.label}
                  label={metric.label}
                  value={metric.value}
                />
              ))}
            </dl>
          </section>

          <ConversationPatterns stats={stats} />

          <section
            className="flex flex-col gap-4"
            aria-label={t`Activity over the past year`}
          >
            <div className="flex flex-wrap items-baseline justify-between gap-2">
              <h3 className="text-sm font-medium">
                <Trans>Activity over the past year</Trans>
              </h3>
              <span className="text-muted-foreground text-xs">
                <Trans>Weekly streak: {stats.streak}</Trans>
              </span>
            </div>
            <YearCalendar
              days={stats.days}
              label={t`Daily conversations`}
              level={(count) => Math.min(count, 4)}
              tooltip={(date, count) => t`${date}. Conversations: ${count}`}
              caption={<Trans>Every conversation adds to your story.</Trans>}
            />
          </section>

          <p className="text-muted-foreground text-xs">
            <Trans>
              Conversation figures include imported transcripts and exclude
              deleted conversations.
            </Trans>
          </p>
        </>
      )}
      <DictationSection />
    </div>
  );
}
