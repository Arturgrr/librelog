import { type ReactNode, type RefCallback, useMemo } from "react";

import { cn } from "@anlg/utils";

import { TimelineItemComponent } from "./item";
import { CurrentTimeIndicator, useCurrentTimeMs } from "./realtime";
import {
  calculateTodayIndicatorPlacement,
  getItemTimestamp,
  type TimelineBucket,
  type TimelineIndicatorPlacement,
  type TimelineItem,
  type TimelinePrecision,
  type TimelineSortOrder,
} from "./utils";

export function TimelineBuckets({
  buckets,
  emptyTodayLabel,
  getFlatItemKeys,
  hasActiveVisibleSession,
  hasToday,
  indicatorIndex,
  registerIndicator,
  selectedIds,
  selectedNodeRef,
  selectedSessionId,
  showCurrentTimeIndicator = true,
  sortOrder = "newest",
  timezone,
}: {
  buckets: TimelineBucket[];
  emptyTodayLabel: ReactNode;
  getFlatItemKeys: () => string[];
  hasActiveVisibleSession: boolean;
  hasToday: boolean;
  indicatorIndex: number;
  registerIndicator: (node: HTMLDivElement | null) => void;
  selectedIds: string[];
  selectedNodeRef: RefCallback<HTMLDivElement>;
  selectedSessionId: string | undefined;
  showCurrentTimeIndicator?: boolean;
  sortOrder?: TimelineSortOrder;
  timezone?: string;
}) {
  return (
    <>
      {buckets.map((bucket, index) => {
        const isToday = bucket.label === "Today";
        const shouldPlaceIndicatorBefore =
          showCurrentTimeIndicator && !hasToday && indicatorIndex === index;
        const shouldRenderIndicatorBefore =
          shouldPlaceIndicatorBefore && !hasActiveVisibleSession;
        const shouldRenderIndicatorAnchorBefore =
          shouldPlaceIndicatorBefore && hasActiveVisibleSession;
        const isTopIndicator = shouldRenderIndicatorBefore && index === 0;

        return (
          <div key={bucket.label} className={cn([isTopIndicator && "pt-3"])}>
            {shouldRenderIndicatorBefore && (
              <div data-sidebar-current-time-header-gap className="py-3">
                <CurrentTimeIndicator
                  ref={registerIndicator}
                  timezone={timezone}
                />
              </div>
            )}
            {shouldRenderIndicatorAnchorBefore && (
              <CurrentTimeAnchor registerIndicator={registerIndicator} />
            )}
            <div
              data-sidebar-timeline-bucket-header
              className={cn([
                "bg-background sticky top-0 z-20 pt-0 pr-1 pb-1 pl-1.5",
              ])}
            >
              <div className="text-faint text-small font-ui-medium truncate">
                {bucket.label}
              </div>
            </div>
            {isToday ? (
              <TodayBucket
                items={bucket.items}
                precision={bucket.precision}
                emptyLabel={emptyTodayLabel}
                registerIndicator={registerIndicator}
                selectedSessionId={selectedSessionId}
                selectedNodeRef={selectedNodeRef}
                sortOrder={sortOrder}
                suppressCurrentTimeIndicator={hasActiveVisibleSession}
                timezone={timezone}
                selectedIds={selectedIds}
                getFlatItemKeys={getFlatItemKeys}
              />
            ) : (
              bucket.items.map((item) => {
                const itemKey = `${item.type}-${item.id}`;
                const selected = item.id === selectedSessionId;
                return (
                  <TimelineItemComponent
                    key={itemKey}
                    item={item}
                    precision={bucket.precision}
                    selected={selected}
                    timezone={timezone}
                    multiSelected={selectedIds.includes(itemKey)}
                    getFlatItemKeys={getFlatItemKeys}
                    selectedNodeRef={selected ? selectedNodeRef : undefined}
                  />
                );
              })
            )}
          </div>
        );
      })}
      {showCurrentTimeIndicator &&
        !hasToday &&
        (indicatorIndex === -1 || indicatorIndex === buckets.length) &&
        (hasActiveVisibleSession ? (
          <CurrentTimeAnchor registerIndicator={registerIndicator} />
        ) : (
          <CurrentTimeIndicator ref={registerIndicator} timezone={timezone} />
        ))}
    </>
  );
}

function CurrentTimeAnchor({
  registerIndicator,
}: {
  registerIndicator: (node: HTMLDivElement | null) => void;
}) {
  return (
    <div
      ref={registerIndicator}
      aria-hidden
      data-sidebar-current-time-anchor
      className="pointer-events-none relative z-20 h-px opacity-0"
    />
  );
}

function TodayBucket({
  emptyLabel,
  items,
  precision,
  registerIndicator,
  selectedSessionId,
  selectedNodeRef,
  sortOrder,
  suppressCurrentTimeIndicator,
  timezone,
  selectedIds,
  getFlatItemKeys,
}: {
  emptyLabel: ReactNode;
  items: TimelineItem[];
  precision: TimelinePrecision;
  registerIndicator: (node: HTMLDivElement | null) => void;
  selectedSessionId: string | undefined;
  selectedNodeRef: RefCallback<HTMLDivElement>;
  sortOrder: TimelineSortOrder;
  suppressCurrentTimeIndicator: boolean;
  timezone?: string;
  selectedIds: string[];
  getFlatItemKeys: () => string[];
}) {
  const currentTimeMs = useCurrentTimeMs();

  const entries = useMemo(
    () =>
      items.map((timelineItem) => ({
        item: timelineItem,
        timestamp: getItemTimestamp(timelineItem),
      })),
    [items],
  );

  const indicatorPlacement = useMemo<TimelineIndicatorPlacement>(
    // currentTimeMs in deps triggers updates as time passes,
    // but we use fresh Date() so indicator positions correctly when entries change immediately (new note).
    () => calculateTodayIndicatorPlacement(entries, new Date(), sortOrder),
    [entries, currentTimeMs, sortOrder],
  );

  const renderedEntries = useMemo(() => {
    if (entries.length === 0) {
      return (
        <>
          {suppressCurrentTimeIndicator ? (
            <CurrentTimeAnchor registerIndicator={registerIndicator} />
          ) : (
            <CurrentTimeIndicator ref={registerIndicator} timezone={timezone} />
          )}
          <div className="text-muted-foreground px-3 py-4 text-center text-sm">
            {emptyLabel}
          </div>
        </>
      );
    }

    const nodes: ReactNode[] = [];

    entries.forEach((entry, index) => {
      if (
        indicatorPlacement.type === "before" &&
        index === indicatorPlacement.index
      ) {
        nodes.push(
          suppressCurrentTimeIndicator ? (
            <CurrentTimeAnchor
              key="current-time-anchor"
              registerIndicator={registerIndicator}
            />
          ) : (
            <CurrentTimeIndicator
              ref={registerIndicator}
              key="current-time-indicator"
              timezone={timezone}
            />
          ),
        );
      }

      const itemKey = `${entry.item.type}-${entry.item.id}`;
      const selected = entry.item.id === selectedSessionId;

      nodes.push(
        <TimelineItemComponent
          key={itemKey}
          item={entry.item}
          precision={precision}
          selected={selected}
          timezone={timezone}
          multiSelected={selectedIds.includes(itemKey)}
          getFlatItemKeys={getFlatItemKeys}
          selectedNodeRef={selected ? selectedNodeRef : undefined}
        />,
      );
    });

    if (indicatorPlacement.type === "after") {
      nodes.push(
        suppressCurrentTimeIndicator ? (
          <CurrentTimeAnchor
            key="current-time-anchor-end"
            registerIndicator={registerIndicator}
          />
        ) : (
          <CurrentTimeIndicator
            ref={registerIndicator}
            key="current-time-indicator-end"
            timezone={timezone}
          />
        ),
      );
    }

    return <>{nodes}</>;
  }, [
    entries,
    emptyLabel,
    indicatorPlacement,
    precision,
    registerIndicator,
    selectedSessionId,
    selectedNodeRef,
    suppressCurrentTimeIndicator,
    timezone,
    selectedIds,
    getFlatItemKeys,
  ]);

  return renderedEntries;
}
