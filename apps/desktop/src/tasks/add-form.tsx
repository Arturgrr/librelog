import { Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import { useMutation } from "@tanstack/react-query";
import { useState } from "react";

import { Plus } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { Input } from "@anlg/ui/components/ui/input";
import { toast } from "@anlg/ui/components/ui/toast";

import { TaskPlacePicker } from "./place-picker";
import { addActionItem, localIsoDate, type TaskPlace } from "./queries";

/** Writes a task. Inside a folder it goes there, so there is no place to ask. */
export function AddTaskForm({
  selfHumanId,
  folder,
  onAdded,
}: {
  selfHumanId: string | null;
  folder?: string;
  onAdded?: (place: TaskPlace) => void;
}) {
  const { t } = useLingui();
  const [place, setPlace] = useState<TaskPlace>(null);
  const add = useMutation({
    mutationFn: (text: string) =>
      addActionItem(text, {
        dueAt: localIsoDate(new Date()),
        ownerHumanId: selfHumanId ?? "",
        place: folder ? { type: "folder", path: folder } : place,
      }),
    onSuccess: () => {
      form.reset();
      onAdded?.(place);
      setPlace(null);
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
      className="flex items-center gap-2"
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
            {folder ? null : (
              <TaskPlacePicker place={place} onChange={setPlace} />
            )}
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
