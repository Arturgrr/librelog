import { useLingui } from "@lingui/react/macro";
import { useCallback, useState } from "react";

import {
  EnvelopeSimple,
  Microphone,
  Quotes,
  X,
} from "@anlg/ui/components/icons";
import { Badge } from "@anlg/ui/components/ui/badge";
import { Button } from "@anlg/ui/components/ui/button";

import {
  removeSessionParticipant,
  useSessionParticipant,
} from "~/session/queries";
import type { ParticipantOrigin } from "~/session/queries/participant-origin";
import { useTabs } from "~/store/zustand/tabs/index";
import { removeHumanSpeakerAssignments } from "~/stt/queries";

const ORIGIN_ICONS = {
  spoke: Microphone,
  mentioned: Quotes,
  invited: EnvelopeSimple,
} as const;

export function ParticipantChip({
  mappingId,
  origins,
}: {
  mappingId: string;
  /** How each person took part, by contact; empty before a transcript. */
  origins?: Record<string, ParticipantOrigin>;
}) {
  const { t } = useLingui();
  const details = useParticipantDetails(mappingId);

  const assignedHumanId = details?.humanId;
  const isSelf = details?.isSelf ?? false;
  const sessionId = details?.sessionId;
  const source = details?.source;

  const { remove: handleRemove, isRemoving } = useRemoveParticipant({
    mappingId,
    assignedHumanId,
    sessionId,
  });

  const handleClick = useCallback(() => {
    if (assignedHumanId && !isSelf) {
      useTabs.getState().openNew({
        type: "contacts",
        state: { selected: { type: "person", id: assignedHumanId } },
      });
    }
  }, [assignedHumanId, isSelf]);

  if (!details || source === "excluded" || isRemoving) {
    return null;
  }

  const { humanName, humanEmail } = details;
  const displayName = isSelf ? t`You` : humanName.trim() || humanEmail?.trim();

  if (!displayName) {
    return null;
  }

  const origin =
    !isSelf && assignedHumanId ? origins?.[assignedHumanId] : undefined;
  const OriginIcon = origin ? ORIGIN_ICONS[origin] : null;
  const originLabel =
    origin === "spoke"
      ? t`Spoke in this meeting`
      : origin === "mentioned"
        ? t`Mentioned, but didn't speak`
        : origin === "invited"
          ? t`Invited, but didn't speak and wasn't mentioned`
          : undefined;

  return (
    <Badge
      variant="secondary"
      className="bg-foreground/10 hover:bg-foreground/15 relative flex cursor-pointer items-center gap-1 overflow-hidden px-2 py-0.5 text-xs"
      onClick={handleClick}
      title={originLabel}
      data-participant-origin={origin}
    >
      {OriginIcon ? (
        <OriginIcon
          aria-label={originLabel}
          className="text-muted-foreground relative size-3 shrink-0"
        />
      ) : null}
      <span className="relative">{displayName}</span>
      <Button
        type="button"
        variant="ghost"
        size="sm"
        className="relative ml-0.5 h-3 w-3 p-0 hover:bg-transparent"
        onClick={(e) => {
          e.stopPropagation();
          handleRemove();
        }}
      >
        <X className="h-2.5 w-2.5" />
      </Button>
    </Badge>
  );
}

function useParticipantDetails(mappingId: string) {
  const participant = useSessionParticipant(mappingId);

  if (!participant) {
    return null;
  }

  return {
    mappingId,
    humanId: participant.humanId,
    humanName: participant.name,
    humanEmail: participant.email || undefined,
    humanJobTitle: participant.jobTitle || undefined,
    humanLinkedinUsername: participant.linkedinUsername || undefined,
    orgId: participant.organizationId || undefined,
    orgName: participant.organizationName || undefined,
    sessionId: participant.sessionId,
    source: participant.source,
    isSelf: participant.isSelf,
  };
}

function useRemoveParticipant({
  mappingId,
  assignedHumanId,
  sessionId,
}: {
  mappingId: string;
  assignedHumanId: string | undefined;
  sessionId: string | undefined;
}) {
  const [isRemoving, setIsRemoving] = useState(false);

  const remove = useCallback(() => {
    setIsRemoving(true);
    void (async () => {
      if (assignedHumanId && sessionId) {
        await removeHumanSpeakerAssignments(sessionId, assignedHumanId);
      }
      await removeSessionParticipant(mappingId);
    })().catch((error) => {
      setIsRemoving(false);
      console.error("[participants] failed to remove participant", error);
    });
  }, [mappingId, assignedHumanId, sessionId]);

  return { remove, isRemoving };
}
