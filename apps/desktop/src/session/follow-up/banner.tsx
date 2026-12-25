import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";

import { Button } from "@anlg/ui/components/ui/button";
import { toast } from "@anlg/ui/components/ui/toast";

import {
  dismissFollowUpSuggestion,
  type LinkedMeeting,
  setFollowUpOf,
  useFollowUpOf,
  useFollowUps,
  useFollowUpSuggestion,
} from "./queries";

import { useLocalUserId } from "~/shared/owner-user";
import { useTabs } from "~/store/zustand/tabs";
import { useSessionActionItems } from "~/tasks/queries";
import { TaskRow } from "~/tasks/task-row";

/**
 * Links this meeting to the one it continues: the previous meeting and its
 * still-open action items, the meetings that continue this one, or a
 * suggestion when a recent meeting looks like the previous one.
 */
export function FollowUpBanner({ sessionId }: { sessionId: string }) {
  const previous = useFollowUpOf(sessionId);
  const followUps = useFollowUps(sessionId);
  const suggestion = useFollowUpSuggestion(sessionId);

  if (!previous && followUps.length === 0 && !suggestion) return null;

  return (
    <div className="note-column shrink-0 pt-1 pb-2 [--note-inset:0.25rem]">
      <div className="bg-card shadow-raised flex flex-col gap-2 rounded-lg px-3 py-2 text-[13px]">
        {previous ? (
          <PreviousMeeting sessionId={sessionId} previous={previous} />
        ) : suggestion ? (
          <Suggestion sessionId={sessionId} suggestion={suggestion} />
        ) : null}
        {followUps.length > 0 ? (
          <p className="text-muted-foreground flex flex-wrap items-center gap-x-2">
            <Trans>Continued in</Trans>
            {followUps.map((meeting) => (
              <MeetingLink key={meeting.id} meeting={meeting} />
            ))}
          </p>
        ) : null}
      </div>
    </div>
  );
}

function PreviousMeeting({
  sessionId,
  previous,
}: {
  sessionId: string;
  previous: LinkedMeeting;
}) {
  const { t } = useLingui();
  const selfHumanId = useLocalUserId();
  const openItems = useSessionActionItems(previous.id).filter(
    (item) => !item.done,
  );
  const unlink = useMutation({
    mutationFn: () => setFollowUpOf(sessionId, null),
    onError: () => toast.error(t`Could not unlink the meetings.`),
  });

  return (
    <>
      <div className="flex items-center justify-between gap-3">
        <p className="text-muted-foreground flex min-w-0 items-center gap-2">
          <Trans>Follows up on</Trans>
          <MeetingLink meeting={previous} />
        </p>
        <Button
          type="button"
          size="sm"
          variant="ghost"
          disabled={unlink.isPending}
          onClick={() => unlink.mutate()}
        >
          <Trans>Unlink</Trans>
        </Button>
      </div>
      {openItems.length > 0 ? (
        <div className="flex flex-col gap-1">
          <p className="text-foreground font-medium">
            <Trans>Open items from the previous meeting</Trans>
          </p>
          <ul className="-mx-2 flex flex-col">
            {openItems.map((item) => (
              <TaskRow
                key={item.id}
                item={item}
                selfHumanId={selfHumanId}
                showNote={false}
                showFolder={false}
                showTags={false}
              />
            ))}
          </ul>
        </div>
      ) : null}
    </>
  );
}

function Suggestion({
  sessionId,
  suggestion,
}: {
  sessionId: string;
  suggestion: LinkedMeeting;
}) {
  const { t } = useLingui();
  const link = useMutation({
    mutationFn: () => setFollowUpOf(sessionId, suggestion.id),
    onError: () => toast.error(t`Could not link the meetings.`),
  });
  const dismiss = useMutation({
    mutationFn: () => dismissFollowUpSuggestion(sessionId, suggestion.id),
    onError: () => toast.error(t`Could not dismiss the suggestion.`),
  });

  return (
    <div className="flex items-center justify-between gap-3">
      <p className="text-muted-foreground flex min-w-0 items-center gap-2">
        <Trans>
          Continue from <MeetingLink meeting={suggestion} />?
        </Trans>
      </p>
      <div className="flex shrink-0 gap-2">
        <Button
          type="button"
          size="sm"
          variant="ghost"
          disabled={dismiss.isPending}
          onClick={() => dismiss.mutate()}
        >
          <Trans>Dismiss</Trans>
        </Button>
        <Button
          type="button"
          size="sm"
          variant="outline"
          disabled={link.isPending}
          onClick={() => link.mutate()}
        >
          <Trans>Link</Trans>
        </Button>
      </div>
    </div>
  );
}

function MeetingLink({ meeting }: { meeting: LinkedMeeting }) {
  const { t, i18n } = useLingui();
  const openNew = useTabs((state) => state.openNew);
  return (
    <button
      type="button"
      className="text-foreground min-w-0 truncate underline-offset-2 hover:underline"
      onClick={() => openNew({ type: "sessions", id: meeting.id })}
    >
      {meeting.title || t`Untitled`}
      <span className="text-muted-foreground ml-1 text-xs">
        {i18n.date(new Date(meeting.date), { dateStyle: "medium" })}
      </span>
    </button>
  );
}
