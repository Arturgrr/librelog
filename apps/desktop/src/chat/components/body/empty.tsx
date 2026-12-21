import { t } from "@lingui/core/macro";
import { useCallback } from "react";

import {
  ArrowsInSimple,
  ArrowsOutSimple,
  ClockCounterClockwise,
  Envelope,
  Lightbulb,
  ListChecks,
  MagnifyingGlass,
  Sparkle,
  Target,
  Trophy,
  UsersThree,
} from "@anlg/ui/components/icons";
import { cn } from "@anlg/utils";

import type { ContextRef } from "~/chat/context/entities";
import { useChatAppearance } from "~/chat/hooks/use-chat-appearance";
import { useTabs } from "~/store/zustand/tabs";

export function ChatBodyEmpty({
  isModelConfigured = true,
  hasContext = false,
  isLiveMeeting = false,
  hasSummary = false,
  onSendMessage,
}: {
  isModelConfigured?: boolean;
  hasContext?: boolean;
  isLiveMeeting?: boolean;
  hasSummary?: boolean;
  onSendMessage?: (
    content: string,
    parts: Array<{ type: "text"; text: string }>,
    contextRefs?: ContextRef[],
  ) => void;
}) {
  const { isDarkAppearance } = useChatAppearance();
  const openNew = useTabs((state) => state.openNew);
  const liveMeetingSuggestions = [
    {
      label: t`Recap the last 5 minutes.`,
      icon: ClockCounterClockwise,
      prompt: t`Recap what was discussed in the last 5 minutes of this meeting. Use the transcript timestamps, where the latest one is now.`,
    },
    {
      label: t`Suggest what to ask next.`,
      icon: Lightbulb,
      prompt: t`Based on the conversation so far, suggest a few questions I could ask next.`,
    },
    {
      label: t`List action items so far.`,
      icon: ListChecks,
      prompt: t`What action items have come up so far in this meeting?`,
    },
    {
      label: t`Coach me toward my goal.`,
      icon: Target,
      prompt: t`Be my live coach for this meeting. My goal is in my notes for it; if I didn't write one, ask me for it in one line and stop. From the latest minutes of the transcript, where the latest timestamp is now, give me two or three short, concrete tips for what to say or ask next to reach the goal, and one thing to avoid. Keep it brief enough to read while I talk.`,
    },
  ];
  const summarySuggestions = hasSummary
    ? [
        {
          label: t`Make the summary shorter.`,
          icon: ArrowsInSimple,
          prompt: t`Make the current summary noticeably shorter than it is now. Keep every decision, owner, deadline, and open question; cut repetition and secondary detail.`,
        },
        {
          label: t`Make the summary longer.`,
          icon: ArrowsOutSimple,
          prompt: t`Make the current summary more detailed than it is now. Add supporting context, rationale, and examples from the transcript without inventing anything.`,
        },
      ]
    : [];
  // Without a meeting, the chat can report across all of them.
  const reportSuggestions = [
    {
      label: t`Commitments by person.`,
      icon: UsersThree,
      prompt: t`Report the commitments people made in my meetings of the last 30 days, grouped by person: what each one committed to, the due date if one was said, whether it is done, and the meeting it came from.`,
    },
    {
      label: t`Decisions and open questions.`,
      icon: MagnifyingGlass,
      prompt: t`Report the decisions made and the questions still open across my meetings of the last 30 days, each with its meeting and date. Leave out questions a later meeting answered.`,
    },
    {
      label: t`Follow a topic across meetings.`,
      icon: ClockCounterClockwise,
      prompt: t`Ask me which topic to follow. Then find every meeting where it came up and report, oldest first, what was said, decided and left open each time, citing the meetings.`,
    },
  ];
  const meetingSuggestions = hasContext
    ? [
        ...summarySuggestions,
        {
          label: t`List action items.`,
          icon: ListChecks,
          prompt: t`What are my action items from this meeting?`,
        },
        {
          label: t`Draft follow-up email.`,
          icon: Envelope,
          prompt: t`Draft a follow-up email to the participants`,
        },
        {
          label: t`Find key decisions.`,
          icon: MagnifyingGlass,
          prompt: t`What were the key decisions that have been made?`,
        },
        {
          label: t`Feedback on how I did.`,
          icon: Trophy,
          prompt: t`Give me feedback on how I did in this meeting, as a coach would. Judge it against the goal in my notes if I wrote one. Say what went well and what to do differently next time, each point tied to a moment in the transcript, and how much of the time I spoke compared to the others.`,
        },
      ]
    : [
        ...summarySuggestions,
        {
          label: t`List action items.`,
          icon: ListChecks,
          prompt: t`What are my outstanding action items across my meetings?`,
        },
        {
          label: t`Draft follow-up email.`,
          icon: Envelope,
          prompt: t`Draft a follow-up email for my most recent meeting.`,
        },
        ...reportSuggestions,
      ];
  const suggestions = isLiveMeeting
    ? liveMeetingSuggestions
    : meetingSuggestions;

  const handleGoToSettings = useCallback(() => {
    openNew({ type: "settings", state: { tab: "intelligence" } });
  }, [openNew]);

  const handleSuggestionClick = useCallback(
    (prompt: string) => {
      onSendMessage?.(prompt, [{ type: "text", text: prompt }]);
    },
    [onSendMessage],
  );

  if (!isModelConfigured) {
    return (
      <div className="flex justify-start py-2 pb-1">
        <div className="flex w-full flex-col">
          <div className="mb-2 flex items-center gap-2">
            <span
              className={cn([
                "text-sm font-medium",
                isDarkAppearance
                  ? "text-primary-foreground"
                  : "text-foreground",
              ])}
            >
              Librelog AI
            </span>
            <BetaChip />
          </div>
          <p
            className={cn([
              "mb-2 text-sm",
              isDarkAppearance
                ? "text-primary-foreground/80"
                : "text-muted-foreground",
            ])}
          >
            {t`Hi, I'm Librelog AI. Set up a language model and I'll be ready to help.`}
          </p>
          <button
            onClick={handleGoToSettings}
            className={cn([
              "bg-primary text-primary-foreground shadow-button-contrast inline-flex h-7 w-fit items-center gap-1.5 rounded-md px-3 text-xs font-medium",
              "hover:bg-primary/90",
            ])}
          >
            <Sparkle size={12} />
            {t`Open AI Settings`}
          </button>
        </div>
      </div>
    );
  }

  return (
    <div className="flex justify-start pb-1">
      <div className="flex w-full flex-col">
        <div className="flex flex-col gap-0.5">
          {suggestions.map(({ label, icon: Icon, prompt }) => (
            <button
              key={label}
              onClick={() => handleSuggestionClick(prompt)}
              className={cn([
                "group grid w-full grid-cols-[1.5rem_minmax(0,1fr)] items-center gap-x-1.5 rounded-md py-2 pr-3 pl-0 text-left text-sm",
                isDarkAppearance
                  ? "text-primary-foreground/85 hover:bg-primary-foreground/10"
                  : "text-muted-foreground hover:bg-hover",
              ])}
            >
              <span className="flex size-6 items-center justify-center">
                <Icon
                  size={16}
                  className={cn([
                    "shrink-0 transition-colors",
                    isDarkAppearance
                      ? "text-primary-foreground/55 group-hover:text-primary-foreground/80"
                      : "text-muted-foreground/75 group-hover:text-foreground",
                  ])}
                />
              </span>
              <span className="min-w-0 truncate">{label}</span>
            </button>
          ))}
        </div>
      </div>
    </div>
  );
}

function BetaChip() {
  return (
    <span
      className={cn([
        "border-border bg-layer-2 text-muted-foreground text-small inline-flex h-[18px] items-center rounded-xs border-[0.5px] px-1.5 font-medium",
      ])}
    >
      {t`Beta`}
    </span>
  );
}
