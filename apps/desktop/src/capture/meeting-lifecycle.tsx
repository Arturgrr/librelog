import { t } from "@lingui/core/macro";
import { listen } from "@tauri-apps/api/event";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { useEffect } from "react";
import { useStore } from "zustand";

import {
  type AnnotationCardAction,
  commands as capture,
  events as captureEvents,
} from "@anlg/plugin-capture";
import { commands as opener } from "@anlg/plugin-opener2";
import { toast } from "@anlg/ui/components/ui/toast";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { CAPTURE_EDITED_EVENT } from "./keys";
import { describeError, revealCapture, unwrap } from "./lifecycle";
import {
  annotationAttachable,
  attachToMeeting,
  captureAttachable,
  findAnnotation,
  refreshMeetingCaptures,
} from "./meeting-captures";
import { captureAvailable } from "./system";

import { listenerStore } from "~/store/zustand/listener/instance";
import { liveMeeting } from "~/stt/live-meeting";

/**
 * Tells the cards which meeting is being recorded, and does what their pin
 * asks. Mounted whether Capture is on or not: an annotation's card has the
 * pin too, and a card may outlive its meeting.
 */
export function MeetingCaptureLifecycle() {
  return captureAvailable() ? <ActiveMeetingCaptures /> : null;
}

function ActiveMeetingCaptures() {
  const meeting = useStore(listenerStore, (state) => liveMeeting(state.live));

  useEffect(() => {
    void capture
      .setMeeting(meeting)
      .then(unwrap)
      .catch((error) => console.error("[capture] meeting", error));
  }, [meeting]);

  useMountEffect(() => {
    let disposed = false;
    const stops: (() => void)[] = [];
    const keep = (stop: () => void) => (disposed ? stop() : stops.push(stop));
    // One at a time, so an edit saved meanwhile finds what was attached.
    let last = Promise.resolve();
    const attaching = new Set<string>();
    const queue = (work: () => Promise<void>, title: () => string) => {
      last = last.then(work).catch((error: unknown) => {
        console.error("[capture] attach", error);
        toast.error(title(), { description: describeError(error) });
      });
    };
    const attach = (
      id: string,
      meeting: string,
      find: () => Promise<Parameters<typeof attachToMeeting>[1]>,
    ) => {
      if (attaching.has(id)) return;
      attaching.add(id);
      queue(
        async () => {
          try {
            await attachToMeeting(meeting, await find());
            unwrap(await capture.cardAttached(id, true));
            toast.success(t`Attached to the meeting`);
          } finally {
            attaching.delete(id);
          }
        },
        () => t`Could not attach it to the meeting`,
      );
    };

    void captureEvents.captureEvent
      .listen(({ payload }) => {
        if (payload.type === "attach") {
          attach(payload.entry.id, payload.meeting, async () =>
            captureAttachable(payload.entry),
          );
        } else if (payload.type === "annotationCard") {
          const { id, action, meeting } = payload;
          if (action !== "attach") {
            void annotationCard(id, action).catch((error: unknown) =>
              toast.error(describeError(error)),
            );
          } else if (meeting) {
            attach(id, meeting, async () =>
              annotationAttachable(await findAnnotation(id)),
            );
          }
        }
      })
      .then(keep);
    void listen<string>(CAPTURE_EDITED_EVENT, ({ payload }) =>
      queue(
        () => refreshMeetingCaptures(payload),
        () => t`Could not update the copy in the meeting`,
      ),
    ).then(keep);
    return () => {
      disposed = true;
      for (const stop of stops) stop();
    };
  });

  return null;
}

async function annotationCard(
  id: string,
  action: Exclude<AnnotationCardAction, "attach">,
) {
  const annotation = await findAnnotation(id);
  if (action === "copy") return writeText(annotation.summary);
  if (action === "show") return revealCapture(annotation.contactSheet);
  unwrap(await opener.openPath(annotation.contactSheet, null));
}
