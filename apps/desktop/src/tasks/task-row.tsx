import { Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import { useMutation } from "@tanstack/react-query";
import { useState } from "react";

import { PencilSimple, Trash } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { Checkbox } from "@anlg/ui/components/ui/checkbox";
import { Input } from "@anlg/ui/components/ui/input";
import { toast } from "@anlg/ui/components/ui/toast";
import { cn } from "@anlg/utils";

import { TaskPlacePicker } from "./place-picker";
import {
  type ActionItem,
  actionItemFolders,
  deleteActionItem,
  localIsoDate,
  moveActionItem,
  placeOf,
  setActionItemDone,
  type TaskPlace,
  updateActionItem,
} from "./queries";

import { removeItemFolder } from "~/folders/membership";
import { FolderLine, FolderPill } from "~/folders/pill";
import { formatCitationTime } from "~/session/citations/markers";
import { openCitedSource } from "~/session/citations/open";
import { IconButton } from "~/shared/ui/icon-button";

export function TaskRow({
  item,
  selfHumanId,
  showNote = true,
  showFolder = true,
}: {
  item: ActionItem;
  selfHumanId: string | null;
  showNote?: boolean;
  showFolder?: boolean;
}) {
  const { t, i18n } = useLingui();
  const [editing, setEditing] = useState(false);
  const isMine = selfHumanId !== null && item.ownerHumanId === selfHumanId;
  const toggle = useMutation({
    mutationFn: (done: boolean) => setActionItemDone(item.id, done),
    onError: () => toast.error(t`Could not update the task.`),
  });
  const remove = useMutation({
    mutationFn: () => deleteActionItem(item.id),
    onError: () => toast.error(t`Could not delete the task.`),
  });

  if (editing) {
    return (
      <li className="border-border rounded-lg border p-3">
        <TaskEditForm
          item={item}
          isMine={isMine}
          selfHumanId={selfHumanId}
          onDone={() => setEditing(false)}
        />
      </li>
    );
  }

  const owner = isMine ? t`Me` : item.ownerName;
  const due = item.dueAt
    ? i18n.date(new Date(`${item.dueAt}T00:00:00`), { dateStyle: "medium" })
    : "";
  const overdue = !item.done && item.dueAt < localIsoDate(new Date());
  const note = item.sessionId ? item.sessionTitle || t`Untitled` : "";
  const content = (
    <>
      <span
        className={cn([
          "text-sm",
          item.done && ["text-muted-foreground line-through"],
        ])}
      >
        {item.text}
      </span>
      <span className="text-muted-foreground flex flex-wrap gap-x-3 text-xs">
        {owner ? <span>{owner}</span> : null}
        {due ? (
          <span className={cn([overdue && "text-danger"])}>
            <Trans>Due {due}</Trans>
          </span>
        ) : null}
        {showFolder ? (
          <FolderLine
            folders={actionItemFolders(item)}
            className="text-xs leading-[inherit]"
          />
        ) : null}
        {note ? (
          <span className="flex min-w-0 gap-1">
            {showNote ? <span className="truncate">{note}</span> : null}
            {item.sourceMs !== null ? (
              <span className="font-mono">
                {formatCitationTime(item.sourceMs)}
              </span>
            ) : null}
          </span>
        ) : null}
      </span>
    </>
  );
  const contentClassName = "flex min-w-0 flex-1 flex-col gap-0.5 text-left";

  return (
    <li className="group hover:bg-hover flex items-start gap-3 rounded-lg px-2 py-2">
      <Checkbox
        className="mt-[3px]"
        checked={item.done}
        disabled={toggle.isPending}
        aria-label={item.done ? t`Mark as open` : t`Mark as done`}
        onCheckedChange={(checked) => toggle.mutate(checked === true)}
      />
      {item.sessionId ? (
        <button
          type="button"
          className={contentClassName}
          title={t`Open the note at this moment`}
          onClick={() => openCitedSource(item.sessionId, { ms: item.sourceMs })}
        >
          {content}
        </button>
      ) : (
        <div className={contentClassName}>{content}</div>
      )}
      <span className="flex shrink-0 opacity-0 group-focus-within:opacity-100 group-hover:opacity-100">
        <IconButton label={t`Edit task`} onClick={() => setEditing(true)}>
          <PencilSimple size={15} />
        </IconButton>
        <IconButton
          label={t`Delete task`}
          disabled={remove.isPending}
          onClick={() => remove.mutate()}
        >
          <Trash size={15} />
        </IconButton>
      </span>
    </li>
  );
}

function TaskEditForm({
  item,
  isMine,
  selfHumanId,
  onDone,
}: {
  item: ActionItem;
  isMine: boolean;
  selfHumanId: string | null;
  onDone: () => void;
}) {
  const { t } = useLingui();
  const save = useMutation({
    mutationFn: (value: {
      text: string;
      ownerName: string;
      ownerIsMe: boolean;
      dueAt: string;
    }) => updateActionItem(item.id, value, selfHumanId),
    onSuccess: onDone,
    onError: () => toast.error(t`Could not save the task.`),
  });
  const place = item.movable ? placeOf(item) : null;
  const move = useMutation({
    mutationFn: (next: TaskPlace) => moveActionItem(item.id, place, next),
    onError: () => toast.error(t`Could not move the task.`),
  });
  const form = useForm({
    defaultValues: {
      text: item.text,
      ownerName: isMine ? "" : item.ownerName,
      ownerIsMe: isMine,
      dueAt: item.dueAt,
    },
    onSubmit: ({ value }) =>
      save.mutateAsync({
        text: value.text.trim(),
        ownerName: value.ownerIsMe ? "" : value.ownerName.trim(),
        ownerIsMe: value.ownerIsMe,
        dueAt: value.dueAt,
      }),
  });

  return (
    <form
      className="flex flex-col gap-2"
      onSubmit={(event) => {
        event.preventDefault();
        event.stopPropagation();
        void form.handleSubmit();
      }}
    >
      <form.Field
        name="text"
        validators={{
          onChange: ({ value }) => (value.trim() ? undefined : t`Required`),
        }}
      >
        {(field) => (
          <Input
            autoFocus
            aria-label={t`Task`}
            value={field.state.value}
            onChange={(event) => field.handleChange(event.target.value)}
          />
        )}
      </form.Field>
      <div className="flex flex-wrap items-center gap-2">
        <form.Field name="ownerIsMe">
          {(meField) => (
            <>
              <form.Field name="ownerName">
                {(field) => (
                  <Input
                    className="w-48"
                    aria-label={t`Owner`}
                    placeholder={t`Owner`}
                    disabled={meField.state.value}
                    value={meField.state.value ? t`Me` : field.state.value}
                    onChange={(event) => field.handleChange(event.target.value)}
                  />
                )}
              </form.Field>
              <label className="text-muted-foreground flex items-center gap-1.5 text-sm">
                <Checkbox
                  checked={meField.state.value}
                  disabled={selfHumanId === null}
                  onCheckedChange={(checked) =>
                    meField.handleChange(checked === true)
                  }
                />
                <Trans>Mine</Trans>
              </label>
            </>
          )}
        </form.Field>
        <form.Field name="dueAt">
          {(field) => (
            <Input
              type="date"
              className="w-40"
              aria-label={t`Due date`}
              value={field.state.value}
              onChange={(event) => field.handleChange(event.target.value)}
            />
          )}
        </form.Field>
        {item.movable ? (
          <TaskPlacePicker
            place={place}
            onChange={(next) => move.mutate(next)}
          />
        ) : null}
        {item.folders
          .filter((path) => place?.type !== "folder" || path !== place.path)
          .map((path) => (
            <FolderPill
              key={path}
              path={path}
              onRemove={() => void removeItemFolder("task", item.id, path)}
            />
          ))}
      </div>
      <div className="flex justify-end gap-2">
        <Button type="button" variant="ghost" size="sm" onClick={onDone}>
          <Trans>Cancel</Trans>
        </Button>
        <form.Subscribe selector={(state) => state.canSubmit}>
          {(canSubmit) => (
            <Button
              type="submit"
              size="sm"
              disabled={!canSubmit || save.isPending}
            >
              <Trans>Save</Trans>
            </Button>
          )}
        </form.Subscribe>
      </div>
    </form>
  );
}
