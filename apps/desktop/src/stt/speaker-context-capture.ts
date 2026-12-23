import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";

import {
  commands as detectCommands,
  type MeetingPlatform,
} from "@anlg/plugin-detect";
import {
  commands as transcriptionCommands,
  type SpeakerContextInterval,
} from "@anlg/plugin-transcription";

import { executeTransaction, liveQueryClient } from "~/db";
import { enqueueDatabaseWrite } from "~/db/write-queue";
import { getStoredSettingValues } from "~/settings/queries";
import {
  APP_MARK_LAG,
  type CallLook,
  CallSpeakerLog,
  PAGE_MARK_LAG,
} from "~/stt/call-speakers";
import { inspectionShowsActiveMeeting } from "~/stt/meeting-accessibility";
import { getSessionParticipantHumanIds } from "~/stt/queries";
import {
  appendSpeakerObservation,
  closeSpeakerContext,
  isSharedMicrophone,
  isPersonalMicrophone,
  parseSpeakerContext,
} from "~/stt/speaker-context";

const captures = new Map<string, ReturnType<typeof createCapture>>();
const POLL_MS = 5_000;
const EVIDENCE_LEASE_MS = 10_000;
const LOOK_MS = 500;
/** While the browser extension says who speaks, the window isn't read too. */
const PAGE_LEASE_MS = 10_000;

/** How long the recording has been paused, or null while it is. */
type PausedClock = () => number | null;

export function startSpeakerContextCapture(
  sessionId: string,
  pausedMs: PausedClock = () => 0,
) {
  if (getCurrentWebviewWindow().label !== "main") return;
  if (!captures.has(sessionId))
    captures.set(sessionId, createCapture(sessionId, pausedMs));
}

/** Who the browser extension saw on the call's own page, at `at`. */
export function observeCallPage(sessionId: string, at: number, look: CallLook) {
  captures.get(sessionId)?.page(at, look);
}

export function observeSpeakerMicrophone(
  sessionId: string,
  update: { device?: string | null; isolated?: boolean; available?: boolean },
) {
  startSpeakerContextCapture(sessionId);
  captures.get(sessionId)?.microphone(update);
}

export function stopSpeakerContextCapture(sessionId: string) {
  const capture = captures.get(sessionId);
  captures.delete(sessionId);
  return capture?.stop() ?? Promise.resolve();
}

function createCapture(sessionId: string, pausedMs: PausedClock) {
  let stopped = false;
  let device: string | null = null;
  let isolated: boolean | null = null;
  let available = true;
  // The app last seen in an active call. Accessibility reads flicker while the call
  // continues, so the call is only over once that app releases the microphone or an
  // inspection positively shows it out of the call.
  let callAppId: string | null = null;
  let callPlatform: MeetingPlatform | null = null;
  let speakers: CallSpeakerLog | null = null;
  let ownName = "";
  let pageSeenAt = 0;
  let looking = false;
  let namesOn = false;
  let generation = 0;
  let pending: Promise<void> | null = null;
  let repoll = false;
  const report = (error: unknown) =>
    console.error("[speaker-context] observation failed", error);
  const persist = (
    observation: SpeakerContextInterval | null,
    at: number,
    observedGeneration?: number,
  ) =>
    enqueueDatabaseWrite(`session:${sessionId}`, async () => {
      const rows = await liveQueryClient.execute<{ context: string | null }>(
        "SELECT json_extract(metadata_json, '$.speaker_context') AS context FROM sessions WHERE id = ? AND deleted_at IS NULL",
        [sessionId],
      );
      if (
        !rows[0] ||
        (observation && (stopped || observedGeneration !== generation))
      )
        return;
      const saved = parseSpeakerContext(rows[0].context);
      speakers ??= new CallSpeakerLog(saved.call_speakers);
      const seen = speakers.take();
      const previous = seen ? { ...saved, call_speakers: seen } : saved;
      const next = observation
        ? appendSpeakerObservation(previous, observation)
        : closeSpeakerContext(previous, at);
      await executeTransaction([
        {
          sql: "UPDATE sessions SET metadata_json = json_set(metadata_json, '$.speaker_context', json(?)), updated_at = ? WHERE id = ? AND deleted_at IS NULL",
          params: [JSON.stringify(next), new Date().toISOString(), sessionId],
        },
      ]);
    });

  const readSetting = () =>
    getStoredSettingValues()
      .then(({ values }) => {
        namesOn = values.meeting_speaker_names === true;
      })
      .catch(report);

  const poll = async () => {
    void readSetting();
    const observedGeneration = generation;
    const at = Date.now();
    const [micResult, inspectionsResult, rows, participantIds, currentDevice] =
      await Promise.all([
        detectCommands.listMicUsingApplications().catch(() => null),
        detectCommands.inspectMeetingAccessibility().catch(() => null),
        liveQueryClient.execute<{ title: string; own_name: string | null }>(
          "SELECT title, (SELECT name FROM humans WHERE id = sessions.owner_user_id AND deleted_at IS NULL) AS own_name FROM sessions WHERE id = ? AND deleted_at IS NULL",
          [sessionId],
        ),
        getSessionParticipantHumanIds(sessionId),
        available && device === null
          ? transcriptionCommands.getCurrentMicrophoneDevice().catch(() => null)
          : Promise.resolve(null),
      ]);
    if (stopped || observedGeneration !== generation || !rows[0]) return;
    const row = rows[0];
    // Only tells your own tile apart from the others; it is not saved.
    ownName = row.own_name?.trim().toLowerCase() ?? "";
    const micApps = micResult?.status === "ok" ? micResult.data : [];
    const inspections =
      inspectionsResult?.status === "ok" ? inspectionsResult.data : [];
    const active = inspections.filter(
      (inspection) =>
        inspection.activeCall &&
        inspectionShowsActiveMeeting(inspection) &&
        micApps.some((app) => app.id === inspection.app.id),
    );
    const participants = participantIds.length
      ? await liveQueryClient.execute<{ human_id: string; name: string }>(
          `SELECT id AS human_id, name FROM humans WHERE id IN (${participantIds.map(() => "?").join(",")}) AND deleted_at IS NULL ORDER BY id`,
          participantIds,
        )
      : [];
    if (stopped || observedGeneration !== generation) return;
    if (active.length === 1) {
      callAppId = active[0]!.app.id;
      callPlatform = active[0]!.platform;
    } else if (callAppId) {
      // A failed lookup proves nothing; only a successful one can show the app let go.
      const releasedMicrophone =
        micResult?.status === "ok" &&
        !micApps.some((app) => app.id === callAppId);
      const leftCall = inspections.some(
        (inspection) =>
          inspection.app.id === callAppId && !inspection.activeCall,
      );
      if (releasedMicrophone || leftCall) callAppId = null;
    }
    const inputDevice = available
      ? (device ?? (currentDevice?.status === "ok" ? currentDevice.data : null))
      : null;
    await persist(
      {
        start_ms: at,
        end_ms: at + EVIDENCE_LEASE_MS,
        active_call: callAppId !== null,
        // Persisted intervals keep this field so older builds can still parse them.
        calendar_call: false,
        // A headset is isolated by construction; for anything else the runtime verdict
        // decides — headphones already keep speaker output out of the mic, and a
        // Bluetooth-swapped replacement is a room mic as far as we know.
        mic_isolated: available
          ? isPersonalMicrophone(inputDevice)
            ? true
            : isolated
          : null,
        shared_microphone: isSharedMicrophone(inputDevice),
        title: row.title,
        // The local user's own name is never read or stored.
        self_names: [],
        participants,
      },
      at,
      observedGeneration,
    );
  };
  const schedule = () => {
    if (stopped || pending) return;
    pending = poll()
      .catch(report)
      .finally(() => {
        pending = null;
        if (repoll) {
          repoll = false;
          schedule();
        }
      });
  };
  const note = (at: number, look: CallLook, lag: typeof APP_MARK_LAG) => {
    const paused = pausedMs();
    // The recording's own time has no pauses in it.
    if (stopped || paused === null) return;
    speakers?.look(
      at - paused,
      {
        ...look,
        people: look.people.map((person) => ({
          ...person,
          isSelf:
            person.isSelf ||
            (ownName !== "" && person.name.trim().toLowerCase() === ownName),
        })),
      },
      lag,
    );
  };
  const lookAtCall = async () => {
    if (looking || !namesOn || !callAppId || !callPlatform) return;
    if (Date.now() - pageSeenAt < PAGE_LEASE_MS) return;
    looking = true;
    try {
      const at = Date.now();
      const result = await detectCommands.readCallSpeakers(
        callAppId,
        callPlatform,
      );
      if (result.status === "ok" && result.data.seen) {
        // A slow window gets looked at less.
        note(at + result.data.elapsedMs / 2, result.data, APP_MARK_LAG);
        await new Promise((done) =>
          setTimeout(done, Math.min(result.data.elapsedMs * 2, 3_000)),
        );
      }
    } catch (error) {
      report(error);
    } finally {
      looking = false;
    }
  };
  const timer = setInterval(schedule, POLL_MS);
  const lookTimer = setInterval(() => void lookAtCall(), LOOK_MS);
  schedule();
  return {
    page(at: number, look: CallLook) {
      pageSeenAt = Date.now();
      note(at, look, PAGE_MARK_LAG);
    },
    microphone(update: {
      device?: string | null;
      isolated?: boolean;
      available?: boolean;
    }) {
      if ("available" in update) available = update.available ?? false;
      if ("device" in update) {
        device = update.device ?? null;
        isolated = null;
      }
      if ("isolated" in update) isolated = update.isolated ?? null;
      generation++;
      // Close the old interval immediately; an asynchronous inspection cannot extend old device evidence.
      const at = Date.now();
      void persist(null, at).catch(report);
      repoll = pending !== null;
      schedule();
    },
    stop() {
      stopped = true;
      generation++;
      clearInterval(timer);
      clearInterval(lookTimer);
      speakers?.release();
      const at = Date.now();
      return persist(null, at).catch(report);
    },
  };
}
