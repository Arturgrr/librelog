import { Plural, Trans, useLingui } from "@lingui/react/macro";
import { type ReactNode, useState } from "react";

import {
  ArrowsMerge,
  Camera,
  ChatCircle,
  DotsThree,
  FunnelSimple,
  ListChecks,
  Note,
  PencilSimple,
  Trash,
} from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@anlg/ui/components/ui/dropdown-menu";
import { focusRingClassName } from "@anlg/ui/lib/focus-ring";
import { cn } from "@anlg/utils";

import { useAskAboutTag } from "./ask";
import { useTagDialog } from "./dialogs";
import { hasTag, isUnderTag, splitTagName } from "./names";
import { openTag } from "./open";
import { useItemTags, useTagTree, useTagUses } from "./queries";
import { TagLine, TagName } from "./tag";

import { useCaptureLibrary } from "~/capture/library";
import { useDictationsByIds } from "~/dictation/history/queries";
import { NoteRows, type NoteRowsItem } from "~/session/components/note-rows";
import { useDateTimeText } from "~/shared/hooks/useDateTimeText";
import { useLocalUserId } from "~/shared/owner-user";
import {
  Breadcrumb,
  EmptyState,
  Page,
  PageHeader,
  RowButton,
  RowCard,
  TileButton,
} from "~/shared/ui/page";
import { Segments } from "~/shared/ui/segments";
import { useCaptureText } from "~/sidebar/captures";
import { useLibrarySelection } from "~/sidebar/library-selection";
import { useTimelineSessionsTable } from "~/sidebar/timeline/queries";
import { type Tab, useTabs } from "~/store/zustand/tabs";
import { actionItemTags, useActionItems } from "~/tasks/queries";
import { TaskRow } from "~/tasks/task-row";

const MAX_NEARBY_TAGS = 5;

export function TabContentTag({ tab }: { tab: Extract<Tab, { type: "tag" }> }) {
  return <TagPage key={tab.id} tag={tab.id} />;
}

function TagPage({ tag }: { tag: string }) {
  const { t } = useLingui();
  const [content, setContent] = useState<"notes" | "tasks" | "items">("notes");
  const ask = useAskAboutTag();
  const showDialog = useTagDialog((state) => state.show);
  const selfHumanId = useLocalUserId();
  const notes: NoteRowsItem[] = Object.entries(useTimelineSessionsTable() ?? {})
    .filter(([, note]) => hasTag(note.tags, tag))
    .map(([id, note]) => ({ id, ...note }));
  const tasks = useActionItems().filter(
    (item) => !item.done && hasTag(actionItemTags(item), tag),
  );
  const subtags = useTagTree().filter(
    ({ path }) =>
      path.startsWith(`${tag}/`) && !path.slice(tag.length + 1).includes("/"),
  );
  const parents = tag.split("/").slice(0, -1);

  return (
    <Page>
      <div className="flex flex-col gap-3">
        <Breadcrumb
          items={[
            { label: t`Tags` },
            ...parents.map((label, index) => ({
              label,
              onClick: () => openTag(parents.slice(0, index + 1).join("/")),
            })),
          ]}
        />
        <PageHeader
          mark="#"
          title={splitTagName(tag).name}
          description={
            <>
              <Plural value={notes.length} one="# note" other="# notes" />
              {" · "}
              <Plural
                value={tasks.length}
                one="# open task"
                other="# open tasks"
              />
            </>
          }
        >
          <Button variant="outline" onClick={() => ask(tag)}>
            <ChatCircle size={14} />
            <Trans>Ask about the tag</Trans>
          </Button>
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <button
                type="button"
                aria-label={t`Tag actions`}
                className={cn([
                  "text-icon-muted hover:bg-hover hover:text-icon flex size-7 items-center justify-center rounded-md",
                  focusRingClassName,
                ])}
              >
                <DotsThree size={16} />
              </button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end">
              <DropdownMenuItem
                onSelect={() => showDialog({ kind: "edit", tag })}
              >
                <PencilSimple size={14} />
                <Trans>Rename or move</Trans>
              </DropdownMenuItem>
              <DropdownMenuItem
                onSelect={() => showDialog({ kind: "merge", tag })}
              >
                <ArrowsMerge size={14} />
                <Trans>Join with another</Trans>
              </DropdownMenuItem>
              <DropdownMenuItem
                onSelect={() => showDialog({ kind: "delete", tag })}
              >
                <Trash size={14} />
                <Trans>Delete tag</Trans>
              </DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
        </PageHeader>
      </div>
      {subtags.length ? (
        <div className="grid gap-2 @lg:grid-cols-2 @2xl:grid-cols-3">
          {subtags.map(({ path, count }) => (
            <TileButton
              key={path}
              icon={<span className="text-faint text-base">#</span>}
              title={splitTagName(path).name}
              detail={<Plural value={count} one="# note" other="# notes" />}
              onClick={() => openTag(path)}
            />
          ))}
        </div>
      ) : null}
      <Segments
        label={t`What has the tag`}
        items={[
          { value: "notes", label: t`Notes` },
          { value: "tasks", label: t`Tasks` },
          { value: "items", label: t`Captures and dictations` },
        ]}
        value={content}
        onChange={setContent}
      />
      {content === "notes" ? (
        <TagNotes tag={tag} notes={notes} />
      ) : content === "tasks" ? (
        tasks.length ? (
          <ul className="-mx-2">
            {tasks.map((item) => (
              <TaskRow key={item.id} item={item} selfHumanId={selfHumanId} />
            ))}
          </ul>
        ) : (
          <EmptyState
            icon={ListChecks}
            title={t`No open task with this tag`}
            description={t`Tasks take the tags of the note they come from.`}
          />
        )
      ) : (
        <TagItems tag={tag} />
      )}
    </Page>
  );
}

function TagNotes({ tag, notes }: { tag: string; notes: NoteRowsItem[] }) {
  const { t } = useLingui();
  const [only, setOnly] = useState<string | null>(null);
  const nearby = [...new Set(notes.flatMap((note) => note.tags ?? []))]
    .filter((other) => !isUnderTag(other, tag))
    .slice(0, MAX_NEARBY_TAGS);

  if (notes.length === 0) {
    return <EmptyState icon={Note} title={t`No note with this tag`} />;
  }
  return (
    <>
      {nearby.length ? (
        <div className="-mt-2 flex flex-wrap items-center gap-1.5">
          <span className="text-muted-foreground flex items-center gap-1 text-xs">
            <FunnelSimple size={13} aria-hidden />
            <Trans>And also</Trans>
          </span>
          {nearby.map((other) => (
            <button
              key={other}
              type="button"
              aria-pressed={only === other}
              onClick={() => setOnly(only === other ? null : other)}
              className={cn([
                "inline-flex h-6 max-w-full items-center rounded-sm px-1.5 text-xs",
                focusRingClassName,
                only === other
                  ? "bg-foreground text-card"
                  : "bg-layer-2 hover:bg-hover",
              ])}
            >
              {only === other ? `#${other}` : <TagName tag={other} />}
            </button>
          ))}
        </div>
      ) : null}
      <NoteRows
        notes={only ? notes.filter((note) => hasTag(note.tags, only)) : notes}
      />
    </>
  );
}

function TagItems({ tag }: { tag: string }) {
  const { t } = useLingui();
  const openNew = useTabs((state) => state.openNew);
  const dateText = useDateTimeText();
  const describe = useCaptureText();
  const captureTags = useItemTags("capture");
  const dictationTags = useItemTags("dictation");
  const uses = useTagUses().filter((use) => isUnderTag(use.tag, tag));
  const idsOf = (type: "capture" | "dictation") =>
    uses.flatMap((use) =>
      use.itemType === type && use.itemId ? [use.itemId] : [],
    );
  const captures = useCaptureLibrary().items;
  const captureIds = new Set(idsOf("capture"));
  const dictations = useDictationsByIds([...new Set(idsOf("dictation"))]);
  const rows: {
    id: string;
    title: string;
    type: ReactNode;
    time: number;
    tags: string[];
    open: () => void;
  }[] = [
    ...captures
      .filter((item) => captureIds.has(item.id))
      .map((item) => ({
        id: item.id,
        ...describe(item),
        time: item.time,
        tags: captureTags.get(item.id) ?? [],
        open: () => {
          useLibrarySelection.setState({ captureId: item.id });
          openNew({ type: "captures" });
        },
      })),
    ...dictations.map((entry) => ({
      id: entry.id,
      title: entry.finalText || entry.rawText,
      type: t`Dictation`,
      time: Date.parse(entry.createdAt),
      tags: dictationTags.get(entry.id) ?? [],
      open: () => {
        useLibrarySelection.setState({ dictationId: entry.id });
        openNew({ type: "dictations" });
      },
    })),
  ].sort((left, right) => right.time - left.time);

  if (rows.length === 0) {
    return (
      <EmptyState
        icon={Camera}
        title={t`No capture or dictation with this tag`}
      />
    );
  }
  return (
    <RowCard>
      {rows.map((row) => (
        <RowButton
          key={row.id}
          onClick={row.open}
          aside={
            <>
              {row.type}, {dateText(row.time)}
            </>
          }
        >
          <span className="truncate font-medium">{row.title}</span>
          <TagLine tags={row.tags} max={3} />
        </RowButton>
      ))}
    </RowCard>
  );
}
