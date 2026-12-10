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

import {
  type ActionItem,
  deleteActionItem,
  setActionItemDone,
  updateActionItem,
} from "./queries";

import { formatCitationTime } from "~/session/citations/markers";
import { openCitedSource } from "~/session/citations/open";

export function TaskRow({
  item,
  selfHumanId,
  showMeeting = true,
}: {
  item: ActionItem;
  selfHumanId: string | null;
  showMeeting?: boolean;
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

  return (
    <li className="group hover:bg-muted/40 flex items-start gap-3 rounded-lg px-2 py-2">
      <Checkbox
        className="mt-0.5"
        checked={item.done}
        disabled={toggle.isPending}
        aria-label={item.done ? t`Mark as open` : t`Mark as done`}
        onCheckedChange={(checked) => toggle.mutate(checked === true)}
      />
      <button
        type="button"
        className="flex min-w-0 flex-1 flex-col gap-0.5 text-left"
        title={t`Open the meeting`}
        onClick={() => openCitedSource(item.sessionId, { ms: item.sourceMs })}
      >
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
            <span>
              <Trans>Due {due}</Trans>
            </span>
          ) : null}
          {showMeeting ? (
            <span className="truncate">{item.sessionTitle || t`Untitled`}</span>
          ) : null}
          {item.sourceMs !== null ? (
            <span>{formatCitationTime(item.sourceMs)}</span>
          ) : null}
        </span>
      </button>
      <div className="flex shrink-0 gap-1 opacity-0 group-focus-within:opacity-100 group-hover:opacity-100">
        <Button
          type="button"
          size="icon"
          variant="ghost"
          className="size-7"
          aria-label={t`Edit task`}
          onClick={() => setEditing(true)}
        >
          <PencilSimple className="size-4" />
        </Button>
        <Button
          type="button"
          size="icon"
          variant="ghost"
          className="size-7"
          aria-label={t`Delete task`}
          disabled={remove.isPending}
          onClick={() => remove.mutate()}
        >
          <Trash className="size-4" />
        </Button>
      </div>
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
