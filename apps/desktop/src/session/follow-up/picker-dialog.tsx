import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { useState } from "react";
import { useDebounceValue } from "usehooks-ts";

import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@anlg/ui/components/ui/dialog";
import { Input } from "@anlg/ui/components/ui/input";
import { toast } from "@anlg/ui/components/ui/toast";

import { setFollowUpOf, usePastMeetings } from "./queries";

export function FollowUpPickerDialog({
  sessionId,
  open,
  onOpenChange,
}: {
  sessionId: string;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const { t, i18n } = useLingui();
  const [search, setSearch] = useState("");
  const [debouncedSearch] = useDebounceValue(search, 200);
  const meetings = usePastMeetings(sessionId, debouncedSearch);
  const link = useMutation({
    mutationFn: (previousId: string) => setFollowUpOf(sessionId, previousId),
    onSuccess: () => onOpenChange(false),
    onError: () => toast.error(t`Could not link the meetings.`),
  });

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-md">
        <div className="flex flex-col gap-1 pr-6">
          <DialogTitle className="text-base font-semibold">
            <Trans>Continue from a previous meeting</Trans>
          </DialogTitle>
          <DialogDescription className="text-muted-foreground text-sm">
            <Trans>
              The summary of this meeting will see the previous one and its open
              action items.
            </Trans>
          </DialogDescription>
        </div>
        <Input
          autoFocus
          placeholder={t`Search meetings`}
          aria-label={t`Search meetings`}
          value={search}
          onChange={(event) => setSearch(event.target.value)}
        />
        <ul className="-mx-2 flex max-h-80 flex-col overflow-y-auto">
          {meetings.length === 0 ? (
            <li className="text-muted-foreground px-2 py-6 text-center text-sm">
              <Trans>No meetings found.</Trans>
            </li>
          ) : (
            meetings.map((meeting) => (
              <li key={meeting.id}>
                <button
                  type="button"
                  disabled={link.isPending}
                  onClick={() => link.mutate(meeting.id)}
                  className="hover:bg-muted flex w-full items-center justify-between gap-3 rounded-md px-2 py-1.5 text-left text-sm"
                >
                  <span className="truncate">
                    {meeting.title || t`Untitled`}
                  </span>
                  <span className="text-muted-foreground shrink-0 text-xs">
                    {i18n.date(new Date(meeting.date), { dateStyle: "medium" })}
                  </span>
                </button>
              </li>
            ))
          )}
        </ul>
      </DialogContent>
    </Dialog>
  );
}
