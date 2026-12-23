import { t } from "@lingui/core/macro";

import { commands as detectCommands } from "@anlg/plugin-detect";
import type { MeetingCapturedChatMessage } from "@anlg/plugin-detect";
import type { BrowserMeetingChatMessage } from "@anlg/plugin-local-api";
import { toast } from "@anlg/ui/components/ui/toast";

import { getStoredSettingValues } from "~/settings/queries";
import { resolveConfigValue } from "~/shared/config";
import { persistMeetingChatRecords } from "~/stt/meeting-chat-records";
import {
  interpretChatAsConsentResponse,
  sessionListeningPolicy,
  type ParticipantConsent,
} from "~/stt/meeting-consent";
import { persistParticipantConsent } from "~/stt/meeting-consent-store";
import { MEETING_DISCLOSURE_MESSAGE } from "~/stt/meeting-disclosure";
import { recordCapturedMeetingPlatform } from "~/stt/meeting-source-apps";

const MEETING_CHAT_CAPTURE_INTERVAL_MS = 5_000;
const MAX_CAPTURED_CHAT_WINDOW = 1_000;
/** The extension cuts long messages, so only their start is compared. */
const MEET_KEY_CHARS = 500;

type ChatSource = "screen" | "browser";

const browserChatReceivers = new Map<
  string,
  (call: string, messages: MeetingCapturedChatMessage[]) => void
>();

/** Takes the Google Meet chat that the browser extension reads for a recording. */
export function receiveBrowserMeetingChat(
  sessionId: string,
  call: string,
  messages: BrowserMeetingChatMessage[],
) {
  browserChatReceivers.get(sessionId)?.(
    call,
    messages.map((message) => ({
      ...message,
      id: "",
      platform: "googleMeet",
      surface: "web",
      direction: null,
    })),
  );
}

export function startMeetingChatCapture({
  sessionId,
  isEnabled,
  isPaused = () => false,
  excludedTexts = [],
  onParticipantDeclined,
}: {
  sessionId: string;
  isEnabled?: () => boolean | Promise<boolean>;
  /** Nothing written in the chat during a pause is kept. */
  isPaused?: () => boolean;
  excludedTexts?: string[];
  onParticipantDeclined?: () => void;
}) {
  toast.dismiss("meeting-chat-capture-warning");
  const excludedMessages = new Set(excludedTexts.map(comparableText));
  const seenSignatures = new Set<string>();
  /** The call each reader has already taken stock of. */
  const baselines = new Map<ChatSource, string>();
  const meet = createMeetChatLedger();
  let saving: Promise<void> = Promise.resolve();
  let stopped = false;
  let inFlight: Promise<void> | null = null;
  let pendingPersistence: Promise<void> | null = null;
  let timeout: ReturnType<typeof setTimeout> | null = null;
  let lastWarning = "";
  let lastRecordedSource = "";
  const settingIsOn =
    isEnabled ??
    (async () =>
      resolveConfigValue(
        "capture_meeting_chat",
        await getStoredSettingValues(),
      ));
  const captureIsEnabled = async () =>
    !isPaused() && (await settingIsOn()) && !isPaused();

  const saveNew = async (
    source: ChatSource,
    { app = "", id: context }: { app?: string; id: string },
    captured: MeetingCapturedChatMessage[],
  ) => {
    if (stopped || !(await captureIsEnabled())) {
      baselines.clear();
      return;
    }
    const messages = captured
      .filter((message) => !excludedMessages.has(comparableText(message.text)))
      .slice(-MAX_CAPTURED_CHAT_WINDOW);
    const call = `${app}\n${context}`;
    const isBaseline = baselines.get(source) !== call;
    if (isBaseline) {
      baselines.set(source, call);
      if (source === "screen") seenSignatures.clear();
    }
    // Two readers can show the same Meet message, each with an id of its own.
    const unseenInMeet = meet.unseen(source, messages, isBaseline);
    const pendingSignatures = new Set<string>();
    const entries = messages.flatMap((message, index) => {
      const sourceSignature =
        message.platform === "googleMeet"
          ? unseenInMeet[index]
          : getCapturedMeetingChatSignature(context, message);
      if (
        !sourceSignature ||
        seenSignatures.has(sourceSignature) ||
        pendingSignatures.has(sourceSignature)
      ) {
        return [];
      }
      if (isBaseline) {
        rememberSignature(seenSignatures, sourceSignature);
        return [];
      }
      pendingSignatures.add(sourceSignature);
      return [
        {
          message: message.id ? message : { ...message, id: sourceSignature },
          sourceSignature,
        },
      ];
    });
    if (entries.length === 0) {
      return;
    }

    if (stopped) {
      return;
    }

    let persistedSignatures: string[];
    const persistence = persistMeetingChatRecords({
      sessionId,
      entries,
    });
    const settledPersistence = persistence.then(
      () => undefined,
      () => undefined,
    );
    pendingPersistence = settledPersistence;
    try {
      persistedSignatures = await persistence;
    } catch (error) {
      console.warn("[listener] failed to persist meeting chat", error);
      return;
    } finally {
      if (pendingPersistence === settledPersistence) {
        pendingPersistence = null;
      }
    }
    if (stopped) {
      return;
    }
    if (!(await captureIsEnabled())) {
      baselines.clear();
      return;
    }
    for (const signature of persistedSignatures) {
      rememberSignature(seenSignatures, signature);
    }
    meet.saved(persistedSignatures);

    const consents: ParticipantConsent[] = [];
    for (const entry of entries) {
      if (!persistedSignatures.includes(entry.sourceSignature)) {
        continue;
      }
      const response = interpretChatAsConsentResponse(
        entry.message.text,
        MEETING_DISCLOSURE_MESSAGE,
      );
      if (!response) {
        continue;
      }
      const consent: ParticipantConsent = {
        sessionId,
        participantKey: entry.message.sender?.trim() || "unidentified",
        status: response,
        source: "explicit_chat_reply",
        updatedAt: new Date().toISOString(),
      };
      consents.push(consent);
      try {
        await persistParticipantConsent(consent);
      } catch (error) {
        console.warn("[listener] failed to persist participant consent", error);
      }
    }
    if (sessionListeningPolicy(consents) === "stop_declined" && !stopped) {
      onParticipantDeclined?.();
    }
  };

  /** One reader's messages at a time, so the other sees what the first saved. */
  const save = (...args: Parameters<typeof saveNew>) => {
    const next = saving.then(() => saveNew(...args));
    saving = next.catch((error) => {
      console.warn("[listener] failed to capture meeting chat", error);
    });
    return saving;
  };

  const receiveFromBrowser = (
    call: string,
    messages: MeetingCapturedChatMessage[],
  ) => void save("browser", { id: call }, messages);
  browserChatReceivers.set(sessionId, receiveFromBrowser);

  const captureOnce = async () => {
    try {
      if (!(await captureIsEnabled())) {
        baselines.clear();
        return;
      }

      const result = await detectCommands.captureMeetingChatMessages();
      if (stopped || !(await captureIsEnabled())) {
        baselines.clear();
        return;
      }
      if (result.status === "error") {
        console.warn("[listener] failed to capture meeting chat", result.error);
        return;
      }

      showCaptureWarning(result.data.warnings, lastWarning);
      lastWarning = result.data.warnings.join("\n");

      const contextId = result.data.contextId?.trim();
      const bundleId = result.data.app?.id;
      if (!bundleId || !contextId) {
        return;
      }

      const sourceSignature = `${bundleId}\n${result.data.platform}`;
      if (sourceSignature !== lastRecordedSource && result.data.app) {
        try {
          await recordCapturedMeetingPlatform(
            sessionId,
            result.data.app,
            result.data.platform,
          );
          lastRecordedSource = sourceSignature;
        } catch (error) {
          console.warn(
            "[listener] failed to persist captured meeting platform",
            error,
          );
        }
      }

      await save(
        "screen",
        { app: bundleId, id: contextId },
        result.data.messages,
      );
    } catch (error) {
      console.warn("[listener] failed to capture meeting chat", error);
    }
  };

  const scheduleCapture = () => {
    if (stopped || timeout) {
      return;
    }

    timeout = setTimeout(() => {
      timeout = null;
      void capture();
    }, MEETING_CHAT_CAPTURE_INTERVAL_MS);
  };

  const capture = () => {
    if (stopped || inFlight) {
      return inFlight ?? Promise.resolve();
    }

    const pendingCapture = captureOnce().finally(() => {
      if (inFlight === pendingCapture) {
        inFlight = null;
        scheduleCapture();
      }
    });
    inFlight = pendingCapture;
    return pendingCapture;
  };

  void capture();

  return async () => {
    stopped = true;
    if (browserChatReceivers.get(sessionId) === receiveFromBrowser)
      browserChatReceivers.delete(sessionId);
    if (timeout) {
      clearTimeout(timeout);
      timeout = null;
    }
    await pendingPersistence;
  };
}

function rememberSignature(signatures: Set<string>, signature: string) {
  signatures.delete(signature);
  signatures.add(signature);
  while (signatures.size > MAX_CAPTURED_CHAT_WINDOW) {
    const oldestSignature = signatures.values().next().value;
    if (oldestSignature === undefined) {
      break;
    }
    signatures.delete(oldestSignature);
  }
}

function showCaptureWarning(warnings: string[], previousWarning: string) {
  const warning = warnings.join("\n");
  if (warning && warning !== previousWarning) {
    console.warn("[listener] meeting chat capture warning", warning);
  }
  if (
    (warning.includes("accessibility permission") ||
      warning.includes("accessibility bus")) &&
    warning !== previousWarning
  ) {
    toast.warning(
      warning.includes("accessibility bus")
        ? t`Meeting chat capture needs the desktop accessibility bus`
        : t`Meeting chat capture needs Accessibility permission in Settings`,
      {
        id: "meeting-chat-capture-warning",
        duration: Infinity,
      },
    );
  }
}

function getCapturedMeetingChatSignature(
  contextId: string,
  message: MeetingCapturedChatMessage,
) {
  return message.id
    ? [contextId, message.platform, message.surface, message.id].join("\n")
    : [
        contextId,
        message.platform,
        message.surface,
        message.sender ?? "",
        message.timestamp ?? "",
        message.text.length,
        hashMeetingChatText(message.text),
      ].join("\n");
}

function hashMeetingChatText(text: string) {
  let first = 0x811c9dc5;
  let second = 0x9e3779b9;
  for (let index = 0; index < text.length; index += 1) {
    const code = text.charCodeAt(index);
    first = Math.imul(first ^ code, 0x01000193);
    second = Math.imul(second ^ code, 0x85ebca6b);
  }
  return [first, second]
    .map((hash) => (hash >>> 0).toString(16).padStart(8, "0"))
    .join("");
}

/** The same text whichever reader it came from: they join lines and show links differently. */
function comparableText(text: string) {
  return text
    .replace(/https?:\/\//g, "")
    .replace(/\/(?=\s|$)/g, "")
    .replace(/\s+/g, "");
}

/**
 * Tells which Google Meet messages are new when the accessibility reader and
 * the browser extension both see the chat. Their ids and senders differ, so a
 * message is its text, its time and how many like it came before.
 */
function createMeetChatLedger() {
  const savedCounts = new Map<string, number>();
  const baselineCounts = new Map<string, number>();
  const signatures = new Map<string, { key: string; nth: number }>();
  const day = new Date().toLocaleDateString("sv");
  const keyOf = ({ text, timestamp }: MeetingCapturedChatMessage) =>
    `${comparableText(text).slice(0, MEET_KEY_CHARS)}\n${(timestamp ?? "").replace(/[\s.]+/g, "").toLowerCase()}`;
  const count = (counts: Map<string, number>, key: string) =>
    counts.get(key) ?? 0;

  return {
    /** For each message, its signature when it is new, or null. */
    unseen(
      source: ChatSource,
      messages: MeetingCapturedChatMessage[],
      isBaseline: boolean,
    ) {
      if (isBaseline)
        for (const key of baselineCounts.keys())
          if (key.startsWith(`${source}\n`)) baselineCounts.delete(key);
      const shown = new Map<string, number>();
      return messages.map((message) => {
        if (message.platform !== "googleMeet") return null;
        const key = keyOf(message);
        const nth = count(shown, key) + 1;
        shown.set(key, nth);
        const baselineKey = `${source}\n${key}`;
        if (isBaseline) {
          baselineCounts.set(baselineKey, nth);
          return null;
        }
        if (nth <= count(baselineCounts, baselineKey)) return null;
        if (nth <= count(savedCounts, key)) return null;
        // One reader may miss the time that the other one sees.
        const text = key.slice(0, key.indexOf("\n") + 1);
        const alike = message.timestamp
          ? count(savedCounts, text) > 0
          : [...savedCounts.keys()].some((other) => other.startsWith(text));
        if (alike) return null;
        const signature = `googleMeet\n${day}\n${key}\n${nth}`;
        signatures.set(signature, { key, nth });
        return signature;
      });
    },
    saved(persisted: string[]) {
      for (const signature of persisted) {
        const found = signatures.get(signature);
        if (found)
          savedCounts.set(
            found.key,
            Math.max(found.nth, count(savedCounts, found.key)),
          );
      }
      signatures.clear();
    },
  };
}
