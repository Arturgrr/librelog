import type { BrowserMeetingCue } from "@anlg/plugin-local-api";

import type { CallLook } from "~/stt/call-speakers";

export type TimedLook = { at: number; look: CallLook };

/**
 * Turns what the extension reports about one call into looks at the call. It
 * reports changes, so each look carries what was last known of the rest.
 */
export function createCueReader(url: string) {
  const code = url.slice(url.lastIndexOf("/") + 1);
  let people: Array<{ id: string; name: string; isSelf: boolean }> = [];
  let speaking: string | null = null;
  let elsewhere = false;

  return (events: BrowserMeetingCue[], now: number): TimedLook[] => {
    const looks: TimedLook[] = [];
    for (const event of events) {
      if (event.kind === "heartbeat") {
        elsewhere = event.meetingCode !== code;
      } else if (event.kind === "speaker") {
        speaking = event.participantId;
      } else {
        people = event.participants.map(({ participantId, name }) => ({
          id: participantId,
          name,
          isSelf: participantId === event.selfId,
        }));
      }
      if (elsewhere || !Number.isFinite(event.at)) continue;
      const index = people.findIndex((person) => person.id === speaking);
      looks.push({
        at: Math.min(event.at, now),
        look: {
          people: people.map(({ name, isSelf }) => ({ name, isSelf })),
          speaking: index < 0 ? null : index,
        },
      });
    }
    return looks;
  };
}
