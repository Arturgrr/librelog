import { Trans, useLingui } from "@lingui/react/macro";
import { useState } from "react";

import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";
import { cn } from "@anlg/utils";

import {
  type ActionItem,
  type ActionItemFilter,
  dueGroup,
  type DueGroup,
  filterActionItems,
  useActionItems,
} from "./queries";
import { TaskRow } from "./task-row";

import { SettingsPageTitle } from "~/settings/page-title";
import { StandardContentWrapper } from "~/shared/main";
import { useLocalUserId } from "~/shared/owner-user";

const ALL_MEETINGS = "all";
const DUE_GROUPS: DueGroup[] = ["overdue", "today", "upcoming", "none"];

export function TabContentTasks() {
  return (
    <StandardContentWrapper>
      <div className="h-full overflow-y-auto">
        <TasksPage />
      </div>
    </StandardContentWrapper>
  );
}

function TasksPage() {
  const { t } = useLingui();
  const items = useActionItems();
  const selfHumanId = useLocalUserId();
  const [filter, setFilter] = useState<ActionItemFilter>({
    status: "open",
    mine: false,
    sessionId: null,
  });
  const visible = filterActionItems(items, filter, selfHumanId);
  const meetings = [
    ...new Map(
      items.map((item) => [item.sessionId, item.sessionTitle]),
    ).entries(),
  ];

  return (
    <div className="mx-auto flex max-w-3xl flex-col gap-5 px-6 py-8">
      <div className="flex flex-col gap-1">
        <SettingsPageTitle title={<Trans>Tasks</Trans>} />
        <p className="text-muted-foreground text-sm">
          <Trans>
            Action items from your meeting summaries. They update when a summary
            is generated again.
          </Trans>
        </p>
      </div>

      <div className="flex flex-wrap items-center gap-2">
        <div className="bg-muted flex rounded-md p-0.5" role="group">
          {(
            [
              ["open", t({ message: "Open", context: "task status" })],
              ["done", t({ message: "Done", context: "task status" })],
            ] as const
          ).map(([status, label]) => (
            <button
              key={status}
              type="button"
              aria-pressed={filter.status === status}
              onClick={() => setFilter({ ...filter, status })}
              className={cn([
                "rounded px-3 py-1 text-sm",
                filter.status === status
                  ? ["bg-background shadow-sm"]
                  : ["text-muted-foreground"],
              ])}
            >
              {label}
            </button>
          ))}
        </div>
        <button
          type="button"
          aria-pressed={filter.mine}
          onClick={() => setFilter({ ...filter, mine: !filter.mine })}
          className={cn([
            "rounded-md border px-3 py-1 text-sm",
            filter.mine
              ? ["border-ring bg-muted"]
              : ["border-border text-muted-foreground"],
          ])}
        >
          <Trans>Mine</Trans>
        </button>
        <Select
          value={filter.sessionId ?? ALL_MEETINGS}
          onValueChange={(value) =>
            setFilter({
              ...filter,
              sessionId: value === ALL_MEETINGS ? null : value,
            })
          }
        >
          <SelectTrigger className="h-8 w-56" aria-label={t`Meeting`}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value={ALL_MEETINGS}>
              <Trans>All meetings</Trans>
            </SelectItem>
            {meetings.map(([id, title]) => (
              <SelectItem key={id} value={id}>
                {title || t`Untitled`}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      </div>

      {visible.length === 0 ? (
        <p className="text-muted-foreground py-12 text-center text-sm">
          {items.length === 0 ? (
            <Trans>
              No action items yet. They appear here after a meeting summary is
              generated.
            </Trans>
          ) : (
            <Trans>No tasks match these filters.</Trans>
          )}
        </p>
      ) : filter.status === "open" ? (
        <OpenTasks items={visible} selfHumanId={selfHumanId} />
      ) : (
        <TaskList items={visible} selfHumanId={selfHumanId} />
      )}
    </div>
  );
}

function OpenTasks({
  items,
  selfHumanId,
}: {
  items: ActionItem[];
  selfHumanId: string | null;
}) {
  const { t } = useLingui();
  const today = localIsoDate(new Date());
  const labels: Record<DueGroup, string> = {
    overdue: t`Overdue`,
    today: t`Due today`,
    upcoming: t`Upcoming`,
    none: t`No due date`,
  };

  return (
    <div className="flex flex-col gap-6">
      {DUE_GROUPS.map((group) => {
        const groupItems = items.filter(
          (item) => dueGroup(item.dueAt, today) === group,
        );
        if (groupItems.length === 0) return null;
        return (
          <section key={group} className="flex flex-col gap-2">
            <h3
              className={cn([
                "text-xs font-medium tracking-wide uppercase",
                group === "overdue"
                  ? ["text-destructive"]
                  : ["text-muted-foreground"],
              ])}
            >
              {labels[group]}
            </h3>
            <TaskList items={groupItems} selfHumanId={selfHumanId} />
          </section>
        );
      })}
    </div>
  );
}

function TaskList({
  items,
  selfHumanId,
}: {
  items: ActionItem[];
  selfHumanId: string | null;
}) {
  return (
    <ul className="flex flex-col gap-1">
      {items.map((item) => (
        <TaskRow key={item.id} item={item} selfHumanId={selfHumanId} />
      ))}
    </ul>
  );
}

function localIsoDate(date: Date): string {
  const month = String(date.getMonth() + 1).padStart(2, "0");
  const day = String(date.getDate()).padStart(2, "0");
  return `${date.getFullYear()}-${month}-${day}`;
}
