import { Trans, useLingui } from "@lingui/react/macro";
import { useState } from "react";

import { FolderSimple, ListChecks, Waveform } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { focusRingClassName } from "@anlg/ui/lib/focus-ring";
import { cn } from "@anlg/utils";

import { AddTaskForm } from "./add-form";
import {
  type ActionItem,
  type ActionItemFilter,
  type ActionItemGroupBy,
  filterActionItems,
  groupActionItems,
  localIsoDate,
  useActionItems,
} from "./queries";
import { TaskRow } from "./task-row";
import { useTasksView } from "./view";

import { FolderFilterChips, toggleFolderFilter } from "~/folders/filter";
import { isUnderFolder } from "~/folders/names";
import { FolderPopover } from "~/folders/picker";
import { useFolderPaths } from "~/session/queries/folders";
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

const RECENT_NOTES = 4;

const setFolders = (folders: string[]) => useTasksView.setState({ folders });

export function TabContentTasks() {
  const { t } = useLingui();
  useCurrentDay();
  const items = useActionItems();
  const selfHumanId = useLocalUserId();
  const { groupBy, mine, folders } = useTasksView();
  const hasFolders = useFolderPaths().length > 0;
  const [status, setStatus] = useState<ActionItemFilter["status"]>("open");
  const record = useNewNoteAndListen();
  const visible = filterActionItems(
    items,
    { status, mine, folders },
    selfHumanId,
  );
  const groups = groupActionItems(visible, groupBy, localIsoDate(new Date()));
  const groupings = [
    { value: "due", label: t`Due date` },
    { value: "folder", label: t`Folder` },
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
            onAdded={(place) => {
              setStatus("open");
              // What was just written must not be hidden by the filter.
              const shown =
                place?.type === "folder" &&
                folders.some((folder) => isUnderFolder(place.path, folder));
              if (!shown) setFolders([]);
            }}
          />
          <FilterBar label={t`Filter tasks`}>
            <FilterChip
              pressed={mine}
              onClick={() => useTasksView.setState({ mine: !mine })}
            >
              <Trans>Only mine</Trans>
            </FilterChip>
            {hasFolders ? (
              <FolderPopover
                withSubfolders
                selected={folders}
                onPick={(path) => setFolders(toggleFolderFilter(folders, path))}
              >
                <FilterChip
                  pressed={folders.length > 0}
                  icon={<FolderSimple size={13} aria-hidden />}
                >
                  <Trans>Folders</Trans>
                </FilterChip>
              </FolderPopover>
            ) : null}
            <FolderFilterChips folders={folders} onChange={setFolders} />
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
                    />
                  ))}
                </ul>
              </section>
            ))
          ) : items.length > 0 &&
            (mine || folders.length > 0 || status === "done") ? (
            <EmptyState
              icon={ListChecks}
              title={
                status === "done"
                  ? t`Nothing done yet`
                  : folders.length
                    ? t`No open task in these folders`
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
