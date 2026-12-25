import { listenerStore } from "~/store/zustand/listener/instance";

type Live = ReturnType<typeof listenerStore.getState>["live"];

/** The session of the meeting being recorded, or null. */
export function liveMeeting(
  live: Pick<Live, "status" | "sessionId"> = listenerStore.getState().live,
): string | null {
  return live.status === "active" ? live.sessionId : null;
}
