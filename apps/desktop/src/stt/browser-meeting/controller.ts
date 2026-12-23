import type {
  BrowserMeetingChatMessage,
  BrowserMeetingEvent,
  BrowserMeetingMessage,
} from "@anlg/plugin-local-api";

import { createCueReader } from "./cues";

import type { CallLook } from "~/stt/call-speakers";

/** The part of the recorder's state a tab follows. */
export type RecorderView = {
  sessionId: string | null;
  active: boolean;
  idle: boolean;
  paused: boolean;
};

export type BrowserMeetingDeps = {
  recorder: () => RecorderView;
  /**
   * Creates a note and starts recording into it. `onCreated` runs before the
   * recording begins. Resolves to null when something else is starting.
   */
  record: (onCreated: (sessionId: string) => void) => Promise<string | null>;
  pause: (paused: boolean) => void;
  stop: () => void;
  send: (connection: string, event: BrowserMeetingEvent) => void;
  look: (sessionId: string, at: number, look: CallLook) => void;
  /** The message for the call's chat, for a recording the tab started. */
  claimNotice: (sessionId: string) => string | null;
  noticePosted: (sessionId: string, outcome: string) => void;
  /** Whether the call's chat goes into the note. */
  keepsChat: () => boolean;
  chat: (
    sessionId: string,
    url: string,
    messages: BrowserMeetingChatMessage[],
  ) => void;
  camera: () => string | null;
  cameraChosen: (outcome: string) => void;
  startTimeoutMs: number;
};

type Tab = {
  connection: string;
  url: string;
  /** Null until the note exists. */
  sessionId: string | null;
  /** The recording ends with the tab only when the tab started it. */
  startedIt: boolean;
  notice: string | null;
  told: "nothing" | "recording" | "paused";
  leaving: boolean;
  read: ReturnType<typeof createCueReader>;
  timer?: ReturnType<typeof setTimeout>;
};

const ANOTHER_TAB = "Librelog is already following another tab.";
const BUSY = "Librelog is still starting or saving a recording. Try again.";
const DIDNT_START =
  "Librelog couldn't start recording. Look at the note in Librelog.";

/**
 * Follows one browser tab at a time: starts or joins a recording when its
 * button is clicked, does what it asks, and tells it what the recorder does.
 */
export function createBrowserMeetingController(deps: BrowserMeetingDeps) {
  let tab: Tab | null = null;

  const drop = (event?: BrowserMeetingEvent) => {
    if (!tab) return;
    clearTimeout(tab.timer);
    if (event) deps.send(tab.connection, event);
    tab = null;
  };

  /** Tells the tab what changed in the recorder since it was last told. */
  const follow = () => {
    if (!tab?.sessionId) return;
    const recorder = deps.recorder();
    const recording = recorder.active && recorder.sessionId === tab.sessionId;
    if (!recording) {
      if (tab.told !== "nothing") drop({ event: "ended" });
      return;
    }
    if (tab.leaving) {
      // It left while the recording was still starting.
      tab.told = "recording";
      deps.stop();
      return;
    }
    if (tab.told === "nothing") {
      clearTimeout(tab.timer);
      const camera = deps.camera();
      tab.told = "recording";
      deps.send(tab.connection, {
        event: "started",
        pausable: true,
        chat: deps.keepsChat(),
        ...(tab.notice ? { notice: tab.notice } : {}),
        ...(camera ? { camera } : {}),
      });
    }
    const now = recorder.paused ? "paused" : "recording";
    if (now === tab.told) return;
    tab.told = now;
    deps.send(tab.connection, {
      event: recorder.paused ? "paused" : "resumed",
    });
  };

  const start = async (connection: string, url: string) => {
    if (tab) {
      if (tab.connection !== connection)
        deps.send(connection, { event: "error", message: ANOTHER_TAB });
      return;
    }
    const recorder = deps.recorder();
    const joined = recorder.active ? recorder.sessionId : null;
    if (!joined && !recorder.idle) {
      deps.send(connection, { event: "error", message: BUSY });
      return;
    }
    const mine: Tab = {
      connection,
      url,
      sessionId: joined,
      startedIt: !joined,
      notice: null,
      told: "nothing",
      leaving: false,
      read: createCueReader(url),
    };
    tab = mine;
    if (joined) {
      follow();
      return;
    }
    let sessionId: string | null = null;
    try {
      sessionId = await deps.record((created) => {
        mine.notice = deps.claimNotice(created);
      });
    } catch (error) {
      console.error("[browser-meeting] failed to start", error);
      if (tab === mine) drop({ event: "error", message: DIDNT_START });
      return;
    }
    if (tab !== mine) return;
    if (!sessionId) {
      drop({ event: "error", message: BUSY });
      return;
    }
    mine.sessionId = sessionId;
    mine.timer = setTimeout(() => {
      if (tab === mine && mine.told === "nothing")
        drop({ event: "error", message: DIDNT_START });
    }, deps.startTimeoutMs);
    follow();
  };

  const leave = () => {
    if (!tab) return;
    if (!tab.startedIt) {
      drop({ event: "detached" });
      return;
    }
    tab.leaving = true;
    if (tab.told !== "nothing") deps.stop();
  };

  return {
    follow,
    receive(connection: string, message: BrowserMeetingMessage) {
      if (message.type === "meeting_start") {
        void start(connection, message.url);
        return;
      }
      if (tab?.connection !== connection) return;
      switch (message.type) {
        case "meeting_pause":
        case "meeting_resume": {
          if (tab.told === "nothing" || tab.leaving) return;
          const paused = message.type === "meeting_pause";
          // Already so, for example because it was done in the app: say it.
          if ((tab.told === "paused") === paused)
            deps.send(connection, { event: paused ? "paused" : "resumed" });
          else deps.pause(paused);
          return;
        }
        case "meeting_stop":
          tab.leaving = true;
          if (tab.told !== "nothing") deps.stop();
          return;
        case "meeting_detach":
          leave();
          return;
        case "meeting_cues":
          if (tab.told === "nothing" || !tab.sessionId) {
            // Still learns who is there.
            tab.read(message.events, Date.now());
            return;
          }
          for (const { at, look } of tab.read(message.events, Date.now()))
            deps.look(tab.sessionId, at, look);
          return;
        case "meeting_chat":
          if (tab.sessionId && tab.notice)
            deps.noticePosted(tab.sessionId, message.outcome);
          return;
        case "meeting_chat_messages":
          if (tab.told !== "nothing" && tab.sessionId && !tab.leaving)
            deps.chat(tab.sessionId, tab.url, message.messages);
          return;
        case "meeting_camera":
          deps.cameraChosen(message.outcome);
      }
    },
  };
}
