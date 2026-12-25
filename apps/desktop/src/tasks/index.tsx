import { Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import { useMutation } from "@tanstack/react-query";
import { useState } from "react";
import { create } from "zustand";

import { ListChecks, Plus, Waveform } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { Input } from "@anlg/ui/components/ui/input";
import { toast } from "@anlg/ui/components/ui/toast";
import { focusRingClassName } from "@anlg/ui/lib/focus-ring";
import { cn } from "@anlg/utils";

import {
  type ActionItem,
  type ActionItemFilter,
  type ActionItemGroupBy,
  addActionItem,
  filterActionItems,
  groupActionItems,
  localIsoDate,
  useActionItems,
} from "./queries";
import { TaskRow } from "./task-row";

import {
  FilterBar,
  FilterChip,
  FilterDivider,
} from "~/settings/ai/shared/filter-chips";
import { SetupCard } from "~/setup/card";
import { useCurrentDay } from "~/shared/hooks/useCurrentDay";
import { useDateTimeText } from "~/shared/hooks/useDateTimeText";
import { useLocalUserId } from "~/shared/owner-user";
import { EmptyState, Page, PageHeader } from "~/shared/ui/page";
import { Segments } from "~/shared/ui/segments";
import { useNewNoteAndListen } from "~/shared/useNewNote";
import { useTimelineSessionsTable } from "~/sidebar/timeline/queries";
import { useTabs } from "~/store/zustand/tabs";
import { TagName } from "~/tags/tag";

const RECENT_NOTES = 4;

// Kept while the app runs, so a visit to a note doesn't reset the screen.
const useTasksView = create<{ groupBy: ActionItemGroupBy; mine: boolean }>(
  () => ({ groupBy: "due", mine: false }),
);

export function TabContentTasks() {
  const { t } = useLingui();
  useCurrentDay();
  const items = useActionItems();
  const selfHumanId = useLocalUserId();
  const { groupBy, mine } = useTasksView();
  const [status, setStatus] = useState<ActionItemFilter["status"]>("open");
  const record = useNewNoteAndListen();
  const visible = filterActionItems(items, { status, mine }, selfHumanId);
  const groups = groupActionItems(visible, groupBy, localIsoDate(new Date()));
  const groupings = [
    { value: "due", label: t`Due date` },
    { value: "folder", label: t`Folder` },
    { value: "tag", label: t`Tag` },
    { value: "note", label: t`Note` },
  ] as const;

  return (
    <Page wide>
      <PageHeader title={<Trans>Tasks</Trans>}>
        <Segments
          label={t`Status`}
          items={[
            {
              value: "open",
              label: t({ message: "Open", context: "task status" }),
            },
            {
              value: "done",
              label: t({ message: "Done", context: "task status" }),
            },
          ]}
          value={status}
          onChange={setStatus}
        />
      </PageHeader>
      <div className="grid gap-x-10 gap-y-8 @3xl:grid-cols-[minmax(0,1fr)_248px]">
        <div className="flex min-w-0 flex-col gap-5">
          <AddTaskForm
            selfHumanId={selfHumanId}
            onAdded={() => setStatus("open")}
          />
          <FilterBar label={t`Filter tasks`}>
            <FilterChip
              pressed={mine}
              onClick={() => useTasksView.setState({ mine: !mine })}
            >
              <Trans>Only mine</Trans>
            </FilterChip>
            <FilterDivider />
            <span className="text-muted-foreground text-xs">
              <Trans>Group by</Trans>
            </span>
            {groupings.map(({ value, label }) => (
              <FilterChip
                key={value}
                pressed={groupBy === value}
                onClick={() => useTasksView.setState({ groupBy: value })}
              >
                {label}
              </FilterChip>
            ))}
          </FilterBar>
          {groups.length ? (
            groups.map((group) => (
              <section key={group.key} className="flex flex-col gap-1">
                <h3
                  className={cn([
                    "px-2 text-xs font-medium",
                    status === "open" && group.key === "overdue"
                      ? "text-danger"
                      : "text-muted-foreground",
                  ])}
                >
                  <GroupTitle by={groupBy} groupKey={group.key} items={items} />{" "}
                  <span className="text-faint font-normal">
                    {group.items.length}
                  </span>
                </h3>
                <ul className="flex flex-col">
                  {group.items.map((item) => (
                    <TaskRow
                      key={item.id}
                      item={item}
                      selfHumanId={selfHumanId}
                      showFolder={groupBy !== "folder"}
                      showNote={groupBy !== "note"}
                      showTags={groupBy !== "tag"}
                    />
                  ))}
                </ul>
              </section>
            ))
          ) : items.length > 0 && (mine || status === "done") ? (
            <EmptyState
              icon={ListChecks}
              title={
                status === "done"
                  ? t`Nothing done yet`
                  : t`Nothing with your name`
              }
            />
          ) : (
            <EmptyState
              icon={ListChecks}
              title={t`No open tasks`}
              description={t`Tasks from your meetings appear here on their own. You can also write one above.`}
            >
              <Button variant="outline" onClick={record}>
                <Waveform size={14} />
                <Trans>Record a meeting</Trans>
              </Button>
            </EmptyState>
          )}
        </div>
        <aside className="flex flex-col gap-6">
          <SetupCard />
          <RecentNotes items={items} />
        </aside>
      </div>
    </Page>
  );
}

function GroupTitle({
  by,
  groupKey,
  items,
}: {
  by: ActionItemGroupBy;
  groupKey: string;
  items: ActionItem[];
}) {
  switch (by) {
    case "due":
      return groupKey === "overdue" ? (
        <Trans>Overdue</Trans>
      ) : groupKey === "today" ? (
        <Trans>Due today</Trans>
      ) : groupKey === "upcoming" ? (
        <Trans>Upcoming</Trans>
      ) : (
        <Trans>No due date</Trans>
      );
    case "folder":
      return groupKey ? (
        groupKey.split("/").join(" / ")
      ) : (
        <Trans>No folder</Trans>
      );
    case "tag":
      return groupKey ? <TagName tag={groupKey} /> : <Trans>No tag</Trans>;
    case "note":
      return groupKey ? (
        items.find((item) => item.sessionId === groupKey)?.sessionTitle || (
          <Trans>Untitled</Trans>
        )
      ) : (
        <Trans>No note</Trans>
      );
  }
}

function AddTaskForm({
  selfHumanId,
  onAdded,
}: {
  selfHumanId: string | null;
  onAdded: () => void;
}) {
  const { t } = useLingui();
  const add = useMutation({
    mutationFn: (text: string) =>
      addActionItem(text, {
        dueAt: localIsoDate(new Date()),
        ownerHumanId: selfHumanId ?? "",
      }),
    onSuccess: () => {
      form.reset();
      onAdded();
    },
    onError: () => toast.error(t`Could not save the task.`),
  });
  const form = useForm({
    defaultValues: { text: "" },
    onSubmit: ({ value }) => {
      const text = value.text.trim();
      if (text) add.mutate(text);
    },
  });

  return (
    <form
      className="flex gap-2"
      onSubmit={(event) => {
        event.preventDefault();
        void form.handleSubmit();
      }}
    >
      <form.Field name="text">
        {(field) => (
          <>
            <Input
              aria-label={t`New task`}
              value={field.state.value}
              placeholder={t`Add a task for today...`}
              onChange={(event) => field.handleChange(event.target.value)}
            />
            <Button
              type="submit"
              variant="outline"
              disabled={!field.state.value.trim() || add.isPending}
            >
              <Plus size={14} />
              <Trans>Add</Trans>
            </Button>
          </>
        )}
      </form.Field>
    </form>
  );
}

function RecentNotes({ items }: { items: ActionItem[] }) {
  const { t } = useLingui();
  const dateText = useDateTimeText();
  const openNew = useTabs((state) => state.openNew);
  const recent = Object.entries(useTimelineSessionsTable() ?? {})
    .sort(([, left], [, right]) =>
      String(right.created_at).localeCompare(String(left.created_at)),
    )
    .slice(0, RECENT_NOTES);

  return (
    <section className="flex flex-col gap-2" aria-label={t`Recent notes`}>
      <h3 className="text-muted-foreground px-2 text-xs font-medium">
        <Trans>Recent notes</Trans>
      </h3>
      <div className="flex flex-col">
        {recent.map(([id, session]) => {
          const open = items.filter(
            (item) => item.sessionId === id && !item.done,
          ).length;
          return (
            <button
              key={id}
              type="button"
              onClick={() => openNew({ type: "sessions", id })}
              className={cn([
                "hover:bg-hover rounded-md px-2 py-2 text-left",
                focusRingClassName,
              ])}
            >
              <span className="font-ui-medium block truncate text-sm">
                {session.title || t`Untitled`}
              </span>
              <span className="text-muted-foreground text-xs">
                {dateText(String(session.created_at))}
                {open ? (
                  <>
                    {" · "}
                    <Trans>Open tasks: {open}</Trans>
                  </>
                ) : null}
              </span>
            </button>
          );
        })}
      </div>
      {recent.length ? null : (
        <p className="text-muted-foreground px-2 text-sm">
          <Trans>No notes yet.</Trans>
        </p>
      )}
      <Button
        variant="ghost"
        className="self-start"
        onClick={() => openNew({ type: "notes" })}
      >
        <Trans>See all notes</Trans>
      </Button>
    </section>
  );
}
